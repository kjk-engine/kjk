//! Checks of the character creator, for `crates/approved_tests`. All of them
//! make their own small banks, hair files and pictures. Two checks compare
//! with numbers that `tools/creator_reference.py` wrote on this computer.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use asset_odyssey::face::FaceFile;
use asset_odyssey::model::{MeshIr, ModelIr, NodeIr, SkinIr};
use serde_json::json;

use super::bank::{Bank, BankSum, Changes};
use super::file::{self, Gender, KeyValue, Outfit, Person, Weights};
use super::hair::{self, Style, StyleKind};
use super::history::History;
use super::random::{self, Random};
use super::regions::{REGIONS, Regions};
use super::skin::{Folders, LAYERS, Layer, Mixer, Recipe};
use super::{bake, repro};

/// The rows of one channel: a mesh, a scale, and the points with their moves
/// and normals.
type Rows = Vec<(u16, f32, Vec<(u32, [i16; 3], [i8; 3])>)>;

/// How many points the three meshes of the made bank have.
const POINTS: [u32; 3] = [5, 7, 4];

fn text(out: &mut Vec<u8>, text: &str) {
    out.extend((text.len() as u16).to_le_bytes());
    out.extend(text.as_bytes());
}

/// The bytes of a bank with one body mesh and two head meshes.
fn bank_bytes(version: u8, channels: &[(&str, Rows)], extra: &serde_json::Value) -> Vec<u8> {
    let mut out = format!("MPFBM00{version}").into_bytes();
    text(&mut out, "mpfbf");
    for x in [0.0f32, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5, 0.3, 0.3, 0.4] {
        out.extend(x.to_le_bytes());
    }
    out.extend(0u16.to_le_bytes());
    out.extend((POINTS.len() as u16).to_le_bytes());
    for (at, count) in POINTS.iter().enumerate() {
        out.push(u8::from(at > 0));
        text(&mut out, ["mhr_body", "hd_face", "hd_face_p1"][at]);
        out.extend(count.to_le_bytes());
    }
    out.extend((channels.len() as u16).to_le_bytes());
    for (name, rows) in channels {
        text(&mut out, name);
        out.extend((rows.len() as u16).to_le_bytes());
        for (mesh, scale, points) in rows {
            out.extend(mesh.to_le_bytes());
            out.extend(scale.to_le_bytes());
            out.extend((points.len() as u32).to_le_bytes());
            for (at, _, _) in points {
                out.extend(at.to_le_bytes());
            }
            for x in points.iter().flat_map(|(_, d, _)| d) {
                out.extend(x.to_le_bytes());
            }
            out.extend(points.iter().flat_map(|(_, _, n)| n).map(|x| *x as u8));
        }
    }
    if version >= 2 {
        let extra = extra.to_string();
        out.extend((extra.len() as u32).to_le_bytes());
        out.extend(extra.as_bytes());
    }
    out
}

const NAMES: [&str; 9] = [
    "macro:weight:max",
    "macro:weight:min",
    "face:brow:pos",
    "face:brow:neg",
    "face:lid:pos",
    "face:lid:neg",
    "corr:brow:lid",
    "shape:one",
    "shape:two",
];

/// Channels with random moves of random points.
fn channels(seed: u64) -> Vec<(&'static str, Rows)> {
    let mut random = Random::new(seed);
    let mut near = |reach: f32| ((random.share() * 2.0 - 1.0) * reach) as i16;
    NAMES
        .iter()
        .map(|name| {
            let mut rows = Rows::new();
            for (mesh, count) in POINTS.iter().enumerate() {
                let points = (0..*count)
                    .filter(|at| !(at + mesh as u32).is_multiple_of(3))
                    .map(|at| {
                        let d = [0; 3].map(|_| near(30000.0));
                        (at, d, [0; 3].map(|_| near(100.0) as i8))
                    })
                    .collect();
                rows.push((mesh as u16, 1e-6 * (mesh + 1) as f32, points));
            }
            (*name, rows)
        })
        .collect()
}

fn slider(id: &str, tab: &str, channel: &str, ends: [&str; 2]) -> serde_json::Value {
    json!({"id": id, "label": id, "tab": tab, "group": "Brows",
        "neg": format!("{channel}:{}", ends[0]), "pos": format!("{channel}:{}", ends[1])})
}

/// The text block of the made bank, without guards.
fn extra() -> serde_json::Value {
    json!({
        "sliders": [
            slider("weight", "body", "macro:weight", ["min", "max"]),
            slider("brow", "face", "face:brow", ["neg", "pos"]),
            slider("lid", "face", "face:lid", ["neg", "pos"]),
            slider("gone", "face", "face:gone", ["neg", "pos"]),
        ],
        "shapes": [
            {"id": "one", "label": "One", "channel": "shape:one"},
            {"id": "two", "label": "Two", "channel": "shape:two"},
        ],
        "corrections": {"corr:brow:lid": ["face:brow:neg", "face:lid:pos"]},
        "bones": {"face:brow:pos": [["head", "FX_01", 0.1, 0.2, 0.3]],
            "macro:weight:max": [["body", "head_g", 0.0, 0.5, 0.0], ["head", "fx_01", 1.0, 0.0, 0.0]]},
        "bind": {"face:brow:pos": [["head", "fx_01", 0.3, 0.2, 0.1]]},
        "skin_points": {"ids": [40, 41, 90], "mesh": [1, 2, 1], "vertex": [0, 3, 6]},
        "head_space": {"hook": [0.0, 1.5, -0.02]},
        "a key of a later version": [1, 2, 3],
    })
}

fn made(extra: &serde_json::Value) -> Bank {
    Bank::from_bytes(&bank_bytes(2, &channels(7), extra)).expect("the made bank is read")
}

fn weights_of(bank: &Bank, sliders: &[(&str, f32)], shapes: &[(&str, f32)]) -> Vec<f32> {
    let list = |items: &[(&str, f32)]| -> Weights {
        items
            .iter()
            .map(|(id, x)| ((*id).to_string(), *x))
            .collect()
    };
    let mut out = Vec::new();
    let regions = BTreeMap::new();
    bank.weights(&list(sliders), &list(shapes), &regions, &[], &mut out);
    out
}

fn weight(bank: &Bank, weights: &[f32], channel: &str) -> f32 {
    weights[bank.channels[channel]]
}

fn close(a: f32, b: f32, room: f32, what: &str) {
    assert!((a - b).abs() <= room, "{what}: {a} instead of {b}");
}

/// The bank's own lists make the panel. A slider without a channel is left
/// out, and keys of later versions do no harm.
pub fn bank_version_two_is_read() {
    let bank = made(&extra());
    assert_eq!((bank.version, bank.prefix.as_str()), (2, "mpfbf"));
    let ids: Vec<&str> = bank.sliders.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["weight", "brow", "lid"]);
    assert_eq!((bank.sliders[1].min, bank.sliders[1].max), (-1.0, 1.0));
    assert_eq!(bank.shapes.len(), 2);
    assert_eq!(bank.hook, Some([0.0, 1.5, -0.02]));
    assert_eq!(bank.skin_points[&41], (2, 3));
    // The names of bones are the same in capitals and in small letters.
    assert_eq!(bank.nodes.len(), 2);

    // A bank of version 1 ends after its channels.
    let old = Bank::from_bytes(&bank_bytes(1, &channels(7), &json!(null))).expect("version 1");
    assert_eq!((old.version, old.sliders.len()), (1, 0));
    assert_eq!(old.channel_list.len(), NAMES.len());
}

/// A file that is cut short, or that names points or bones that do not exist,
/// gives an error and no crash.
pub fn damaged_banks_are_refused() {
    let bytes = bank_bytes(2, &channels(7), &extra());
    for end in 0..bytes.len() {
        assert!(Bank::from_bytes(&bytes[..end]).is_err(), "cut at {end}");
    }
    let far = vec![("face:brow:pos", vec![(1, 1.0, vec![(7, [0; 3], [0; 3])])])];
    assert!(Bank::from_bytes(&bank_bytes(2, &far, &json!({}))).is_err());
    let mesh = vec![("face:brow:pos", vec![(3, 1.0, vec![])])];
    assert!(Bank::from_bytes(&bank_bytes(2, &mesh, &json!({}))).is_err());
    for wrong in [
        json!({"skin_points": {"ids": [1], "mesh": [1], "vertex": [7]}}),
        json!({"skin_points": {"ids": [1, 2], "mesh": [1], "vertex": [0]}}),
        json!({"bones": {"face:brow:pos": [["tail", "a", 0, 0, 0]]}}),
    ] {
        assert!(
            Bank::from_bytes(&bank_bytes(2, &channels(7), &wrong)).is_err(),
            "{wrong}"
        );
    }
}

/// Twenty random characters after one another. Only the changed channels are
/// added, and the sum stays the same as one that is made from nothing.
pub fn sums_match_a_plain_sum() {
    let list = channels(7);
    let bank = made(&extra());
    let mut sum = BankSum::new(&bank, Arc::default());
    let mut random = Random::new(99);
    for round in 0..20 {
        let mut value = || random.share() * 3.0 - 1.5;
        let sliders = [("weight", value()), ("brow", value()), ("lid", value())];
        let shapes = [("one", value().abs()), ("two", value().abs())];
        let weights = weights_of(&bank, &sliders, &shapes);
        let corrected =
            weight(&bank, &weights, "face:brow:neg") * weight(&bank, &weights, "face:lid:pos");
        close(
            weight(&bank, &weights, "corr:brow:lid"),
            corrected,
            0.0,
            "correction",
        );
        sum.set(&bank, &weights);
        for (mesh, count) in POINTS.iter().enumerate() {
            let mut plain = vec![[0.0f64; 6]; *count as usize];
            for (name, rows) in &list {
                let w = f64::from(weight(&bank, &weights, name));
                for (at, d, n) in rows
                    .iter()
                    .filter(|r| r.0 == mesh as u16)
                    .flat_map(|r| &r.2)
                {
                    for axis in 0..3 {
                        let scale = f64::from(1e-6 * (mesh + 1) as f32);
                        plain[*at as usize][axis] += f64::from(d[axis]) * scale * w;
                        plain[*at as usize][axis + 3] += f64::from(n[axis]) * 2.0 / 127.0 * w;
                    }
                }
            }
            for (at, plain) in plain.iter().enumerate() {
                for axis in 0..3 {
                    let what = format!("round {round}, mesh {mesh}, point {at}");
                    close(sum.pos[mesh][at][axis], plain[axis] as f32, 1e-6, &what);
                    close(sum.nrm[mesh][at][axis], plain[axis + 3] as f32, 2e-5, &what);
                }
            }
        }
        let bone = |name| {
            bank.nodes
                .iter()
                .position(|(_, node)| node == name)
                .expect("bone")
        };
        let (brow, heavy) = (
            weight(&bank, &weights, "face:brow:pos"),
            weight(&bank, &weights, "macro:weight:max"),
        );
        close(
            sum.bones[bone("fx_01")][0],
            0.1 * brow + heavy,
            1e-5,
            "bone",
        );
        close(sum.binds[bone("fx_01")][0], 0.3 * brow, 1e-5, "bind");
        close(
            sum.bones[bone("head_g")][1],
            0.5 * heavy,
            1e-5,
            "bone of the body",
        );
    }
}

/// A slider that moves adds its own channel and no other one.
pub fn one_slider_adds_one_channel() {
    let bank = made(&extra());
    let mut sum = BankSum::new(&bank, Arc::default());
    let first = sum.set(
        &bank,
        &weights_of(&bank, &[("weight", 0.4), ("brow", 0.2)], &[("one", 1.0)]),
    );
    assert_eq!(first.channels, 3);
    let next = weights_of(&bank, &[("weight", 0.4), ("brow", 0.3)], &[("one", 1.0)]);
    assert_eq!(sum.set(&bank, &next).channels, 1);
    let none = sum.set(&bank, &next);
    assert_eq!((none.channels, none.nodes), (0, false));
    assert!(none.meshes.iter().all(|changed| !changed));
    assert_eq!(Changes::all(&bank).meshes, vec![true; POINTS.len()]);
    // Back at rest, nothing is left of the changes.
    sum.set(&bank, &weights_of(&bank, &[], &[]));
    for d in sum.pos.iter().flatten().flatten() {
        close(*d, 0.0, 1e-6, "rest");
    }
}

/// A guard adds weight when one of its rows is below 0, by the distance of
/// the lowest row. It runs after the corrections and leaves the sliders alone.
pub fn guards_add_what_the_lowest_row_lacks() {
    let mut extra = extra();
    extra["guards"] = json!([
        {"label": "The brow must not cover the eye",
         "rows": [
            {"base": 0.5, "of": {"face:brow:neg": -1.0}},
            {"base": 0.9, "of": {"face:brow:neg": -1.0, "corr:brow:lid": -2.0, "not in the bank": -50.0}},
         ],
         "add": {"face:brow:pos": 0.5, "face:lid:neg": 0.25, "not in the bank": 1.0}},
        // This guard sees what the first one added.
        {"rows": [{"base": 0.0, "of": {"face:brow:pos": -1.0}}], "add": {"shape:one": 2.0}},
    ]);
    let bank = made(&extra);
    assert_eq!(bank.guards.len(), 2);

    // Both rows are above 0, so nothing changes.
    let weights = weights_of(&bank, &[("brow", -0.4)], &[]);
    assert_eq!(
        weights,
        weights_of(&made(&self::extra()), &[("brow", -0.4)], &[])
    );

    // The first row is lowest: 0.5 - 0.8 = -0.3.
    let weights = weights_of(&bank, &[("brow", -0.8)], &[]);
    close(
        weight(&bank, &weights, "face:brow:neg"),
        0.8,
        1e-6,
        "the slider's own weight",
    );
    close(
        weight(&bank, &weights, "face:brow:pos"),
        0.15,
        1e-6,
        "first addition",
    );
    close(
        weight(&bank, &weights, "face:lid:neg"),
        0.075,
        1e-6,
        "second addition",
    );
    close(
        weight(&bank, &weights, "shape:one"),
        0.3,
        1e-6,
        "the next guard",
    );

    // The second row is lowest: 0.9 - 0.8 - 2 * 0.8 * 0.5 = -0.7. Then both
    // ends of the lid slider have a weight.
    let weights = weights_of(&bank, &[("brow", -0.8), ("lid", 0.5)], &[]);
    close(
        weight(&bank, &weights, "corr:brow:lid"),
        0.4,
        1e-6,
        "correction",
    );
    close(
        weight(&bank, &weights, "face:brow:pos"),
        0.35,
        1e-6,
        "first addition",
    );
    close(
        weight(&bank, &weights, "face:lid:neg"),
        0.175,
        1e-6,
        "second addition",
    );
    close(
        weight(&bank, &weights, "face:lid:pos"),
        0.5,
        1e-6,
        "the slider's own weight",
    );
    // The points move with the weights that the guard gave.
    let mut sum = BankSum::new(&bank, Arc::default());
    assert_eq!(sum.set(&bank, &weights).channels, 6);

    // A bank without guards loads and keeps the plain weights.
    let plain = made(&self::extra());
    assert!(plain.guards.is_empty());
    let weights = weights_of(&plain, &[("brow", -0.8)], &[]);
    close(
        weight(&plain, &weights, "face:brow:pos"),
        0.0,
        0.0,
        "no guard",
    );
}

/// The nose of one face with the rest of another one. A region follows the
/// whole face until it has faces of its own, and the guards look at the eyes.
pub fn regions_take_their_own_faces() {
    let mut extra = extra();
    extra["guards"] = json!([{"rows": [{"base": 0.5, "of": {"shape:two": -1.0}}],
        "add": {"face:brow:pos": 1.0}}]);
    extra["bones"]["shape:one"] = json!([["head", "fx_01", 1.0, 0.0, 0.0]]);
    let bank = made(&extra);
    // Each point belongs to one region, and the bones to the nose.
    let one = |at: usize| std::array::from_fn(|k| f32::from(u8::from(k == at % REGIONS.len())));
    let points = |count: u32| (0..count as usize).map(one).collect();
    let regions = Arc::new(Regions {
        points: vec![Vec::new(), points(POINTS[1]), points(POINTS[2])],
        nodes: vec![one(1); bank.nodes.len()],
        bones: Vec::new(),
    });
    let whole = Weights::from([("one".to_string(), 0.8)]);
    let sum_of = |own: &BTreeMap<String, Weights>, whole: &Weights| {
        let mut weights = Vec::new();
        bank.weights(&Weights::new(), whole, own, &[], &mut weights);
        let mut sum = BankSum::new(&bank, Arc::clone(&regions));
        sum.set(&bank, &weights);
        (sum, weight(&bank, &weights, "face:brow:pos"))
    };
    let two = Weights::from([("two".to_string(), 0.6)]);
    let own = |region: &str| BTreeMap::from([(region.to_string(), two.clone())]);
    let (first, _) = sum_of(&BTreeMap::new(), &whole);
    let (second, guard) = sum_of(&BTreeMap::new(), &two);
    close(guard, 0.1, 1e-6, "the guard of the second face");

    let (nose, guard) = sum_of(&own("nose"), &whole);
    close(guard, 0.0, 0.0, "a nose does not move the guard");
    for (mesh, count) in POINTS.into_iter().enumerate().skip(1) {
        for at in 0..count as usize {
            let from = if at % REGIONS.len() == 1 {
                &second
            } else {
                &first
            };
            // The guard added a brow to the second face, which is not part of
            // the nose.
            let guarded = bank.channel_list[bank.channels["face:brow:pos"]]
                .deltas
                .iter()
                .find(|d| usize::from(d.mesh_idx) == mesh)
                .and_then(|d| {
                    Some((
                        d.pos_scale,
                        d.dpos[d.indices.iter().position(|i| *i as usize == at)?],
                    ))
                });
            for axis in 0..3 {
                let brow = match guarded {
                    Some((scale, d)) if at % REGIONS.len() == 1 => 0.1 * scale * f32::from(d[axis]),
                    _ => 0.0,
                };
                close(
                    nose.pos[mesh][at][axis],
                    from.pos[mesh][at][axis] - brow,
                    1e-6,
                    &format!("mesh {mesh}, point {at}"),
                );
            }
        }
    }
    let bone = (bank.nodes.iter().position(|(_, node)| node == "fx_01")).expect("the bone");
    close(
        first.bones[bone][0],
        0.8,
        1e-6,
        "the bone with the whole face",
    );
    close(
        nose.bones[bone][0],
        0.0,
        1e-6,
        "the bone belongs to the nose",
    );
    let (_, guard) = sum_of(&own("eyes"), &whole);
    close(guard, 0.1, 1e-6, "eyes of the second face");
}

/// The lids of a changed face close with its own numbers: the controls take
/// the change, the drivers take it through the mix, and the size scales both.
pub fn face_file_follows_the_sliders() {
    let mut extra = extra();
    extra["face"] = json!({"face:lid:pos": [[1, 0, 0.5], [2, 1, -0.25]]});
    extra["face_scale"] = json!({"macro:weight:max": 0.1});
    extra["driver_mix"] = json!([[0, 1, 2.0], [1, 0, 4.0]]);
    let bank = made(&extra);
    let mut sum = BankSum::new(&bank, Arc::default());
    sum.set(
        &bank,
        &weights_of(&bank, &[("lid", 0.5), ("weight", 1.0)], &[]),
    );
    let base = FaceFile {
        bones: vec!["fx_01".into()],
        controls: vec!["a".into(), "b".into()],
        drivers: vec!["jaw".into(), "brow".into()],
        follow: vec![1.0; 12],
        control: vec![2.0; 12],
        ..FaceFile::default()
    };
    let file = sum.face_file(&bank, &base);
    // Matrices are stored column after column, six rows in a column.
    close(
        file.control[1],
        (2.0 + 0.25) * 1.1,
        1e-6,
        "control a, row 1",
    );
    close(
        file.control[6 + 2],
        (2.0 - 0.125) * 1.1,
        1e-6,
        "control b, row 2",
    );
    close(file.control[0], 2.2, 1e-6, "control a, row 0");
    close(
        file.follow[6 + 1],
        (1.0 + 0.25 * 2.0) * 1.1,
        1e-6,
        "driver 1, row 1",
    );
    close(
        file.follow[2],
        (1.0 - 0.125 * 4.0) * 1.1,
        1e-6,
        "driver 0, row 2",
    );
    close(file.follow[0], 1.1, 1e-6, "driver 0, row 0");
}

/// A hair file with four points on two control points and one triangle of skin.
fn hair_bytes(beard: bool) -> Vec<u8> {
    let mut data: Vec<u8> = Vec::new();
    let mut add = |kind: &str, shape: &[usize], values: &[f32]| {
        let at = data.len();
        for x in values {
            match kind {
                "f4" => data.extend(x.to_le_bytes()),
                "u2" => data.extend((*x as u16).to_le_bytes()),
                // These numbers are exact with 16 bits.
                "f2" => {
                    let bits: u16 = match *x {
                        0.0 => 0,
                        0.25 => 0x3400,
                        0.5 => 0x3800,
                        0.75 => 0x3a00,
                        _ => 0x3c00,
                    };
                    data.extend(bits.to_le_bytes());
                }
                _ => panic!("{kind}"),
            }
        }
        while !data.len().is_multiple_of(4) {
            data.push(0);
        }
        json!({"at": at, "type": kind, "shape": shape})
    };
    let v: Vec<f32> = (0..12).map(|x| x as f32 * 0.01).collect();
    let mut level = json!({
        "parts": [{"name": "hair", "first": 0, "triangles": 2}],
        "v": add("f4", &[4, 3], &v),
        "n": add("f4", &[4, 3], &[0.0, 1.0, 0.0].repeat(4)),
        "uv": add("f4", &[4, 2], &[0.0; 8]),
        "f": add("u2", &[2, 3], &[0.0, 1.0, 2.0, 1.0, 2.0, 3.0]),
        "bones": add("f4", &[4, 3], &[0.0, 0.0, 1.0].repeat(4)),
        "controls": add("u2", &[2], &[40.0, 90.0]),
        "control_rest": add("f4", &[2, 3], &[0.0, 1.6, 0.0, 0.1, 1.7, 0.0]),
        "share": add("f2", &[4, 2], &[1.0, 0.0, 0.0, 1.0, 0.5, 0.5, 0.25, 0.75]),
        "skin": add("u2", &[3], &[40.0, 41.0, 90.0]),
        "skin_rest": add("f4", &[3, 3], &[0.0, 1.6, 0.0, 0.0, 1.6, 0.1, 0.1, 1.7, 0.0]),
        "tri": add("u2", &[4, 3], &[0.0, 1.0, 2.0].repeat(4)),
        "bary": add("f4", &[4, 3], &[0.5, 0.25, 0.25].repeat(4)),
        "near": add("f4", &[4], &[0.0, 0.0, 1.0, 0.5]),
    });
    let mut head = json!({"id": "made", "label": "Made", "texture": "hr_made"});
    if beard {
        // The first triangle follows two bones, and the second one two others.
        head["kind"] = "beard".into();
        head["bone_names"] = json!(["neck_g", "fx_01", "fx_02", "head_g"]);
        level["parts"] = json!([
            {"name": "hair", "first": 0, "triangles": 1, "joints": [1, 3]},
            {"name": "hair", "first": 1, "triangles": 1, "joints": [1, 2, 3]},
        ]);
        let joints = [3, 1, 0, 0, 1, 3, 0, 0, 3, 0, 0, 0, 2, 3, 0, 0].map(|x| x as f32);
        level["joint"] = add("u2", &[4, 4], &joints);
        let weights = [
            0.75, 0.25, 0.0, 0.0, 0.5, 0.5, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.25, 0.75, 0.0, 0.0,
        ];
        level["weight"] = add("f4", &[4, 4], &weights);
        level.as_object_mut().expect("a level").remove("bones");
    }
    head["levels"] = json!([level]);
    let mut out = b"KJKHAIR1".to_vec();
    let head = head.to_string();
    out.extend((head.len() as u32).to_le_bytes());
    out.extend(head.as_bytes());
    out.extend(data);
    out
}

/// The three steps that fit hair to a head, with numbers worked out by hand.
pub fn hair_follows_controls_and_skin() {
    let bytes = hair_bytes(false);
    let style = Style::from_bytes(&bytes, 0).expect("the made hair file is read");
    // Point 40 moves up by 0.02, point 90 moves forward by 0.04, and point 41
    // moves to the side by 0.08.
    let moved = style.moved(|id| {
        Some(match id {
            40 => [0.0, 1.62, 0.0],
            41 => [0.08, 1.6, 0.1],
            90 => [0.1, 1.7, 0.04],
            _ => return None,
        })
    });
    let far = [
        [0.0, 0.02, 0.0],
        [0.0, 0.0, 0.04],
        [0.0, 0.01, 0.02],
        [0.0, 0.005, 0.03],
    ];
    let near = [0.02, 0.01, 0.01];
    for (i, share) in [0.0, 0.0, 1.0, 0.5].into_iter().enumerate() {
        for (axis, near) in near.into_iter().enumerate() {
            let want = style.v[i][axis] + far[i][axis] + share * (near - far[i][axis]);
            close(
                moved[i][axis],
                want,
                1e-6,
                &format!("hair point {i}, axis {axis}"),
            );
        }
    }
    // A head without a point leaves that point's share where it was.
    assert_eq!(style.moved(|_| None), style.v);
    // Both ways between the head model and the body give the same place.
    let (p, hook) = ([0.03, 1.7, 0.08], [0.0, 1.5, -0.02]);
    let back = hair::on_body(hair::in_head(p, hook), hook);
    (0..3).for_each(|axis| close(back[axis], p[axis], 1e-6, "there and back"));
    // Every shortened file gives an error.
    for end in 0..bytes.len() - 2 {
        assert!(Style::from_bytes(&bytes[..end], 0).is_err(), "cut at {end}");
    }
}

/// Each piece of a beard follows the bones that the file names for its points,
/// whatever order the head has them in.
pub fn beard_follows_its_own_bones() {
    let style = Style::from_bytes(&hair_bytes(true), 0).expect("the made beard is read");
    assert_eq!(style.kind, StyleKind::Beard);
    let names = ["root", "HEAD_G", "fx_02", "neck_g", "fx_01", "hd_face"];
    let nodes = (names.iter().enumerate())
        .map(|(k, name)| {
            let place = [0.1 * k as f32, 0.0, 0.2];
            NodeIr {
                name: (*name).into(),
                parent: (k > 0).then_some(0),
                translation: place,
                rotation: [0.0, 0.0, 0.0, 1.0],
                world: asset_odyssey::model::matrix(place, [0.0, 0.0, 0.0, 1.0]),
                animated: true,
            }
        })
        .collect();
    let face = MeshIr {
        node: 5,
        positions: vec![[0.0; 3]],
        normals: vec![[0.0, 0.0, 1.0]],
        uv1: vec![[0.0; 2]],
        uv2: Vec::new(),
        indices: vec![0, 0, 0],
        texture: Some("mpfbm_face".into()),
        lightmap: None,
        transparency_hint: 0,
        skinned: true,
        shadow: true,
        self_illum: [0.0; 3],
        alpha: 1.0,
        ambient: [1.0; 3],
        diffuse: [1.0; 3],
        uv_scroll: None,
        skin: Some(SkinIr {
            joints: vec![1],
            inverse_binds: vec![asset_odyssey::model::matrix([0.0; 3], [0.0, 0.0, 0.0, 1.0])],
            rest_inverse_binds: Vec::new(),
            vertex_joints: vec![[0; 4]],
            vertex_weights: vec![[1.0, 0.0, 0.0, 0.0]],
        }),
        dangly: None,
        referenced: false,
    };
    let mut ir = ModelIr {
        id: 0,
        name: "made".into(),
        supermodel: None,
        nodes,
        meshes: vec![face],
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: false,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    };
    let points = vec![[0.0; 3]; 4];
    let worn = hair::wear(&mut ir, &style, &points, "hr_made");
    let want: [&[(&str, f32)]; 4] = [
        &[("HEAD_G", 0.75), ("fx_01", 0.25)],
        &[("fx_01", 0.5), ("HEAD_G", 0.5)],
        &[("HEAD_G", 1.0)],
        &[("fx_02", 0.25), ("HEAD_G", 0.75)],
    ];
    assert_eq!(worn.meshes.len(), 2);
    for (piece, (mesh, ids)) in worn.meshes.iter().enumerate() {
        let mesh = &ir.meshes[*mesh];
        assert_eq!(ir.nodes[mesh.node].name, format!("hd_beard_p{}", piece + 1));
        let skin = mesh.skin.as_ref().expect("a skin");
        assert_eq!(skin.joints.len(), piece + 2);
        for (at, id) in ids.iter().enumerate() {
            let follows: Vec<(&str, f32)> = (skin.vertex_joints[at].iter())
                .zip(skin.vertex_weights[at])
                .filter(|(_, weight)| *weight > 0.0)
                .map(|(slot, weight)| {
                    let bone = skin.joints[usize::from(*slot)];
                    (ir.nodes[bone].name.as_str(), weight)
                })
                .collect();
            assert_eq!(follows, want[*id as usize], "piece {piece}, point {id}");
        }
    }
    // A head without one of the bones wears no beard.
    ir.nodes[4].name = "other".into();
    assert!(
        hair::wear(&mut ir, &style, &points, "hr_made")
            .meshes
            .is_empty()
    );
}

/// The paint below a beard has the beard's colour. It comes and goes with the
/// beard, and the stubble of a shaved face stays as it is.
pub fn beard_paints_the_skin_below_it() {
    let mut person = Person::new(Gender::Male);
    let stubble = |person: &Person| person.skin.layers.get("stubble").cloned();
    person
        .skin
        .layers
        .insert("stubble".into(), Layer::Amount(0.3));
    person.set_beard("");
    assert_eq!(stubble(&person), Some(Layer::Amount(0.3)));
    person.set_hair_color("hair", [0.5, 0.4, 0.2]);
    person.set_beard("goatee");
    let below = stubble(&person).expect("the paint below the beard");
    assert_ne!(below, Layer::Amount(0.3));
    let color = person.look.beard_keys.get("hair_color").copied();
    assert_eq!(color, Some(KeyValue::Color([0.5, 0.4, 0.2])));
    person.set_hair_color("beard", [0.6, 0.6, 0.6]);
    assert_ne!(stubble(&person), Some(below));
    let text = file::to_text(&person).expect("written");
    let again = file::from_text(&text).expect("read");
    assert_eq!(again.look, person.look);
    person.set_beard("");
    assert_eq!((stubble(&person), person.look.beard.as_str()), (None, ""));
}

/// A folder of our own for one check.
fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("kjk_creator_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(path.join("layers")).expect("a folder for the check");
    path
}

fn grey(path: &Path, size: u32, value: impl Fn(u32, u32) -> u8) {
    image::GrayImage::from_fn(size, size, |x, y| image::Luma([value(x, y)]))
        .save(path)
        .expect("a picture for the check");
}

/// The skin recipe against the same sums done here one texel at a time.
pub fn skin_mix_follows_the_recipe() {
    const SIZE: u32 = 64;
    let dir = folder("skin");
    let rgb = |name: &str, texel: [u8; 3]| {
        image::RgbImage::from_pixel(SIZE, SIZE, image::Rgb(texel))
            .save(dir.join(name))
            .expect("a picture for the check");
    };
    rgb("face_color.png", [100, 150, 120]);
    rgb("face_normal.png", [128, 128, 255]);
    grey(&dir.join("face_rough.png"), SIZE, |_, _| 128);
    grey(&dir.join("face_cavity.png"), SIZE, |_, _| 255);
    grey(&dir.join("face_thin.png"), SIZE, |_, _| 0);
    // The mask of the lipstick grows from left to right.
    grey(&dir.join("layers/lipstick.png"), SIZE, |x, _| (x * 4) as u8);
    // These wrinkles tilt the skin up by 0.5 everywhere.
    image::RgbImage::from_pixel(SIZE, SIZE, image::Rgb([128, 191, 238]))
        .save(dir.join("layers/wrinkles_eyes_n.png"))
        .expect("a picture for the check");
    // The picture is stored at half of its red, and the file says so.
    std::fs::write(dir.join("skin.json"), r#"{"gain": [2.0, 1.0, 1.0]}"#).expect("the facts");
    let folders = Folders {
        face: dir.clone(),
        layers: dir.join("layers"),
        scalp: None,
        stubble: None,
    };
    let mut mixer = Mixer::open(folders).expect("the made face is read");
    let paint = [0.6, 0.2, 0.25];
    let lipstick = Layer::Values {
        color: Some(paint),
        amount: Some(0.5),
        rough: Some(-0.2),
        height: None,
    };
    let recipe = Recipe {
        tone: [0.9, 0.8, 1.0],
        layers: BTreeMap::from([
            ("lipstick".to_string(), lipstick),
            ("wrinkles_eyes".to_string(), Layer::Amount(0.5)),
        ]),
        ..Recipe::default()
    };
    let go = AtomicBool::new(false);
    let maps = mixer
        .compose(&recipe, SIZE as usize, &go)
        .expect("the skin is mixed");
    let base = [200.0 / 255.0 * 0.9, 150.0 / 255.0 * 0.8, 120.0 / 255.0];
    for x in 0..SIZE as usize {
        let at = 20 * SIZE as usize + x;
        let m = (x * 4) as f32 / 255.0 * 0.5;
        for c in 0..3 {
            let want = (base[c] * (1.0 - m) + paint[c] * m) * 255.0;
            close(f32::from(maps.color[at * 3 + c]), want, 2.0, "colour");
        }
        close(
            f32::from(maps.rough[at]),
            128.0 - m * 0.2 * 255.0,
            1.0,
            "roughness",
        );
        // Half of a slope of 63 / 127 tilts the flat skin up.
        let slope = 63.0f32 / 127.0 * 0.5;
        close(
            f32::from(maps.normal[at * 3 + 1]),
            (slope / slope.hypot(1.0) * 0.5 + 0.5) * 255.0,
            1.5,
            "normal",
        );
    }
    let unknown = Recipe {
        layers: BTreeMap::from([("war_paint".to_string(), Layer::Amount(1.0))]),
        ..Recipe::default()
    };
    assert!(mixer.compose(&unknown, SIZE as usize, &go).is_err());
    // Green points up in the engine's normal map as well.
    let engine = mixer
        .engine(&recipe, SIZE as usize, [true; 3], &go)
        .expect("engine maps");
    let normal = engine.normal.expect("the normal map was asked for");
    assert_eq!(
        normal[20 * SIZE as usize * 4 + 1],
        maps.normal[20 * SIZE as usize * 3 + 1]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A character with something in every field.
fn person() -> Person {
    let mut person = Person::new(Gender::Female);
    person.id = "test_1".into();
    person.label = "Test One".into();
    person.set_slider("brow", 0.31, 0.0);
    person.set_slider("weight", -1.25, 0.0);
    person.shapes.insert("one".into(), 0.6);
    let nose = Weights::from([("two".to_string(), 1.0)]);
    person.regions.insert("nose".into(), nose);
    person.look.eye = "eye_green_color".into();
    person.set_hair("bastila");
    person.set_hair_color("hair", [0.2, 0.1, 0.05]);
    person
        .look
        .eye_keys
        .insert("eye_wet".into(), KeyValue::Number(0.7));
    person.look.underwear = "navy".into();
    person.look.fit = "natural".into();
    person.skin.tone = [0.9, 0.8, 0.75];
    person
        .skin
        .layers
        .insert("freckles".into(), Layer::Amount(0.4));
    let lips = Layer::Values {
        color: Some([0.5, 0.2, 0.2]),
        amount: Some(0.6),
        rough: Some(-0.1),
        height: None,
    };
    person.skin.layers.insert("lipstick".into(), lips);
    person.outfit = Some(Outfit {
        id: "jedi_robe".into(),
        ..Outfit::default()
    });
    person
}

/// A saved character comes back the same, and a file of `character.py` keeps
/// the keys that only that tool reads.
pub fn character_file_keeps_everything() {
    let mut one = person();
    one.others
        .insert("expression".into(), json!({"smile": 0.2}));
    let dir = folder("file");
    let path = file::save(&dir, &one).expect("saved");
    assert_eq!(path, dir.join("characters").join("test_1.json"));
    assert_eq!(file::load(&path).expect("loaded"), one);
    assert_eq!(file::list(&dir), ["test_1"]);
    let text = std::fs::read_to_string(&path).expect("the file");
    let value: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(
        (&value["hair"], &value["gender"]),
        (&json!("bastila"), &json!("female"))
    );
    assert_eq!(value["sliders"]["brow"], json!(0.31));
    for wrong in [
        "",
        "Test",
        "a b",
        "../a",
        "abcdefghijklmnopqrstuvwxyz0123456",
    ] {
        one.id = wrong.into();
        assert!(file::save(&dir, &one).is_err(), "{wrong:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);

    let tool = json!({
        "gender": "male", "face": "someone_face.npz",
        "expression": {"brow_down": 0.1},
        "look": {"eye": "eye_brown_color", "brow_keys": {"hair_tint": [0.1, 0.1, 0.1]}},
        "skin": {"tone": [1.0, 0.95, 0.9], "layers": {"stubble": 0.6,
            "lipstick": {"color": [0.5, 0.3, 0.3], "amount": 0.2}}},
    });
    let read = file::from_text(&tool.to_string()).expect("read");
    assert_eq!(
        (read.gender, read.look.eye.as_str()),
        (Gender::Male, "eye_brown_color")
    );
    // What the file leaves out is as on the plain head.
    assert_eq!(read.look.brow, "brow_male");
    assert_eq!(read.skin.layers["stubble"], Layer::Amount(0.6));
    let again = file::to_text(&read).expect("written");
    let again: serde_json::Value = serde_json::from_str(&again).expect("JSON");
    assert_eq!(
        (&again["face"], &again["expression"]),
        (&tool["face"], &tool["expression"])
    );
    assert_eq!(again["skin"]["layers"], tool["skin"]["layers"]);

    // The body takes the tone of the face, on top of the `skin_tone` that the
    // tools write into the textures of the head and the body.
    let tools = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/hero_human/stage.py"
    );
    let tools = std::fs::read_to_string(tools).expect("the tools");
    let [r, g, b] = super::look::SKIN_TONE;
    let same = format!("\"skin_tone\": [{r:?}, {g:?}, {b:?}]");
    assert!(tools.contains(&same), "stage.py does not have {same}");
    let KeyValue::Color(tone) = read.body_keys()["skin_tone"] else {
        panic!("the tone is a colour");
    };
    for (tone, right) in tone.iter().zip([r, g * 0.95, b * 0.9]) {
        assert!((tone - right).abs() < 5e-4, "{tone} is not {right}");
    }
    // A picked colour takes the place of both, and the plain one is no tone.
    let mut person = read.clone();
    person.look.skin_keys = keys_of("skin_tone", [0.9, 0.8, 0.7]);
    person.set_skin_color([0.53, 0.47, 0.4]);
    let KeyValue::Color(body) = person.body_keys()["skin_tone"] else {
        panic!("the body has a colour");
    };
    for (own, right) in body.iter().zip([0.53, 0.47, 0.4]) {
        assert!((own - right).abs() < 1e-5, "{own} is not {right}");
    }
    assert_eq!(person.skin_color(), body);
    person.set_skin_color(super::look::SKIN_TONE);
    assert_eq!((person.skin.tone, person.body_keys().len()), ([1.0; 3], 0));
    assert!(Person::new(Gender::Male).body_keys().is_empty());
}

fn keys_of(name: &str, color: [f32; 3]) -> file::Keys {
    file::Keys::from([(name.to_string(), KeyValue::Color(color))])
}

/// Undo and redo go through whole characters. A new change ends the redo.
pub fn undo_and_redo() {
    let mut now = Person::new(Gender::Female);
    let mut history = History::new(now.clone());
    let plain = now.clone();
    assert!(!history.undo(&mut now), "there is nothing to undo yet");
    now.set_slider("brow", 0.5, 0.0);
    assert!(history.note(&now));
    assert!(
        !history.note(&now),
        "the same character makes no second step"
    );
    now.look.hair = "bastila".into();
    // This change was not noted yet. Undo takes it back all the same.
    let last = now.clone();
    assert!(history.undo(&mut now));
    assert_eq!((now.sliders.len(), now.look.hair.as_str()), (1, ""));
    assert!(history.undo(&mut now));
    assert_eq!(now, plain);
    assert!(!history.undo(&mut now));
    assert!(history.redo(&mut now) && history.redo(&mut now));
    assert_eq!(now, last);
    assert!(!history.redo(&mut now));
    history.undo(&mut now);
    now.set_slider("brow", -0.2, 0.0);
    history.note(&now);
    assert!(!history.redo(&mut now), "a new change ends the redo");
    assert_eq!(history.steps().1, 0);
    // The oldest steps are dropped.
    for step in 0..500 {
        now.set_slider("brow", step as f32 * 0.001 + 0.01, 0.0);
        history.note(&now);
    }
    assert_eq!(history.steps().0, 200);
}

/// The same number gives the same face. Values follow a normal distribution
/// with the spread 0.35 and stay within 0.9. Locked groups and other tabs stay.
pub fn random_faces_repeat() {
    let mut extra = extra();
    let mut sliders: Vec<serde_json::Value> = (0..200)
        .map(|at| slider(&format!("s{at}"), "face", "face:brow", ["neg", "pos"]))
        .collect();
    sliders[0]["group"] = json!("Nose");
    sliders.push(slider("weight", "body", "macro:weight", ["min", "max"]));
    extra["sliders"] = json!(sliders);
    let bank = made(&extra);
    let draw = |seed, strength, locked: &[&str]| {
        let mut values = Weights::from([("weight".to_string(), 0.3), ("s0".to_string(), 0.77)]);
        let locked: BTreeSet<String> = locked.iter().map(|x| (*x).to_string()).collect();
        random::face(&bank, "face", seed, strength, &locked, &mut values);
        values
    };
    assert_eq!(draw(5, 1.0, &[]), draw(5, 1.0, &[]));
    assert_ne!(draw(5, 1.0, &[]), draw(6, 1.0, &[]));
    let locked = draw(5, 1.0, &["Nose"]);
    close(locked["s0"], 0.77, 0.0, "a locked group");
    close(locked["weight"], 0.3, 0.0, "another tab");
    let mut free = draw(5, 1.0, &[]);
    assert_ne!(free.insert("s0".into(), 0.77), Some(0.77));
    assert_eq!(free, locked, "a lock changes nothing else");

    let values: Vec<f32> = (0..50)
        .flat_map(|seed| {
            let mut values = draw(seed, 1.0, &[]);
            values.remove("weight");
            // Values close to 0 are not kept.
            (0..200).map(move |at| values.get(&format!("s{at}")).copied().unwrap_or(0.0))
        })
        .collect();
    let mean = values.iter().sum::<f32>() / values.len() as f32;
    let spread =
        (values.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / values.len() as f32).sqrt();
    close(mean, 0.0, 0.015, "mean");
    close(spread, 0.35, 0.02, "spread");
    assert!(values.iter().all(|x| x.abs() <= 0.9));
    let strong = draw(5, 3.0, &[]);
    assert!(strong.values().any(|x| x.abs() == 0.9));
    assert!(strong.values().all(|x| x.abs() <= 0.9));
}

/// A repro line gives back the character that wrote it. A line from before
/// the creator still sets the sliders that it names.
pub fn repro_line_gives_the_character_back() {
    let bank = made(&extra());
    let mut one = person();
    one.look.brow_keys.clear();
    let words = repro::words(&one).join(" ");
    let line = format!("KJK-REPRO/1 | fit=natural | uwc=navy {words}");
    let snapshot = crate::repro::parse_repro(&line).expect("the line is read");
    let mut plain = Person::new(Gender::Female);
    plain.id.clone_from(&one.id);
    plain.label.clone_from(&one.label);
    let back = repro::read(&snapshot, &bank, plain.clone());
    assert_eq!(back, one, "{line}");
    assert!(
        repro::words(&plain).is_empty(),
        "the plain character needs no words"
    );

    let old = "KJK-REPRO/1 | macro=gender:0,weight:0.75,age:0.5 | morph=brow:0.4,unknown:1 | skin=sss:0.5";
    let snapshot = crate::repro::parse_repro(old).expect("an old line is read");
    let back = repro::read(&snapshot, &bank, plain);
    close(
        back.sliders["weight"],
        0.5,
        1e-6,
        "half of the way from 0.5 to 1",
    );
    close(back.sliders["brow"], 0.4, 1e-6, "a slider");
    assert_eq!(back.sliders.len(), 2, "{:?}", back.sliders);
    assert_eq!(back.look.skin_keys["skin_sss"], KeyValue::Number(0.5));
}

/// The names that a bake writes its files under.
pub fn bake_names() {
    let names = bake::Names::read("mira", &[]).expect("names from the character");
    for name in [&names.body, &names.head, &names.textures] {
        assert!(file::good_id(name) && name.len() <= 16, "{name}");
    }
    let words = names.words("mira");
    let words: Vec<&str> = words.iter().skip(2).map(String::as_str).collect();
    let again = bake::Names::read("mira", &words).expect("the same names again");
    assert_eq!(
        (again.body, again.head),
        (names.body.clone(), names.head.clone())
    );
    assert!(bake::Names::read("mira", &["body=a/b"]).is_err());
    assert!(bake::Names::read("mira", &["head=a_name_that_is_too_long_for_the_game"]).is_err());
}

fn floats(path: &Path) -> Vec<f32> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

fn furthest(a: impl IntoIterator<Item = f32>, b: &[f32]) -> f32 {
    let mut count = 0;
    let far = (a.into_iter().zip(b))
        .inspect(|_| count += 1)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert_eq!(count, b.len(), "the lists differ in length");
    far
}

/// The bank reader, the hair and the skin against the Python tools, on the
/// real banks. `dir` is the folder that `tools/creator_reference.py` wrote.
pub fn matches_the_python_tools(dir: &Path) {
    let text = std::fs::read_to_string(dir.join("reference.json")).expect("reference.json");
    let all: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let list = |value: &serde_json::Value| value.as_array().cloned().unwrap_or_else(Vec::new);
    let word = |value: &serde_json::Value| value.as_str().unwrap_or("").to_string();
    let mut far = [0.0f32; 4];
    let mut worst_hair: f32 = 0.0;
    for bank_row in list(&all["banks"]) {
        let bytes = std::fs::read(word(&bank_row["file"])).expect("the bank");
        let bank = Bank::from_bytes(&bytes).expect("the bank is read");
        let mut sum = BankSum::new(&bank, Arc::default());
        for recipe in list(&bank_row["recipes"]) {
            let person: Person = serde_json::from_value(recipe["person"].clone()).expect("person");
            let mut weights = Vec::new();
            bank.weights(
                &person.sliders,
                &person.shapes,
                &person.regions,
                &[],
                &mut weights,
            );
            sum.set(&bank, &weights);
            let name = word(&recipe["name"]);
            let file = |kind: &str| floats(&dir.join(format!("{name}_{kind}.f32")));
            let whole = |rows: &[Vec<[f32; 3]>]| -> Vec<f32> {
                (rows.iter().zip(&bank.meshes))
                    .flat_map(|(rows, mesh)| {
                        let missing = mesh.vert_count as usize - rows.len();
                        (rows.iter().copied()).chain(std::iter::repeat_n([0.0; 3], missing))
                    })
                    .flatten()
                    .collect()
            };
            far[0] = far[0].max(furthest(whole(&sum.pos), &file("pos")));
            far[1] = far[1].max(furthest(whole(&sum.nrm), &file("nrm")));
            // The bones come in the order of their names.
            let order: BTreeMap<_, _> = (bank.nodes.iter().enumerate())
                .map(|(at, (side, node))| ((*side, node.clone()), at))
                .collect();
            let rows = |rows: &[[f32; 3]]| -> Vec<f32> {
                order.values().flat_map(|at| rows[*at]).collect()
            };
            far[2] = far[2].max(furthest(rows(&sum.bones), &file("bones")));
            far[3] = far[3].max(furthest(rows(&sum.binds), &file("binds")));
            for style_row in list(&recipe["hair"]) {
                let style = Style::read(Path::new(&word(&style_row["file"]))).expect("hair");
                let places = floats(&dir.join(word(&style_row["head"])));
                let moved = style.moved(|id| places.as_chunks::<3>().0.get(id as usize).copied());
                let want = floats(&dir.join(word(&style_row["moved"])));
                let apart = (moved.iter().zip(want.as_chunks::<3>().0))
                    .map(|(a, b)| (0..3).map(|x| (a[x] - b[x]).powi(2)).sum::<f32>().sqrt())
                    .fold(0.0, f32::max);
                println!("{name} {}: {:.4} mm apart", style.id, apart * 1000.0);
                worst_hair = worst_hair.max(apart);
            }
        }
    }
    println!(
        "points {:.6} mm, normals {:.6}, bones {:.6} mm, binds {:.6} mm",
        far[0] * 1000.0,
        far[1],
        far[2] * 1000.0,
        far[3] * 1000.0
    );
    println!("hair at most {:.4} mm", worst_hair * 1000.0);
    assert!(far[0] < 2e-6 && far[1] < 1e-4 && far[2] < 2e-6 && far[3] < 2e-6);
    assert!(worst_hair < 5e-5, "hair points are more than 0.05 mm apart");

    for row in list(&all["skins"]) {
        let recipe: Recipe = serde_json::from_value(row["recipe"].clone()).expect("recipe");
        assert!(
            recipe
                .layers
                .keys()
                .all(|id| LAYERS.iter().any(|def| def.id == id))
        );
        let face = PathBuf::from(word(&row["face"]));
        let folders = Folders {
            layers: face.join("layers"),
            face,
            scalp: row["scalp"].as_str().map(PathBuf::from),
            stubble: row["stubble"].as_str().map(PathBuf::from),
        };
        let mut mixer = Mixer::open(folders).expect("the face is read");
        let size = row["size"].as_u64().unwrap_or(0) as usize;
        let maps = mixer
            .compose(&recipe, size, &AtomicBool::new(false))
            .expect("mixed");
        let name = word(&row["name"]);
        for (kind, own) in [
            ("color", &maps.color),
            ("rough", &maps.rough),
            ("normal", &maps.normal),
        ] {
            let want = std::fs::read(dir.join(format!("{name}_{kind}.u8"))).expect("a skin");
            assert_eq!(own.len(), want.len());
            let apart: Vec<u8> = own.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).collect();
            let most = apart.iter().max().copied().unwrap_or(0);
            let mean = apart.iter().map(|x| f64::from(*x)).sum::<f64>() / apart.len() as f64;
            println!("skin {name} {kind}: at most {most} of 255, {mean:.4} on average");
            assert!(most <= 2, "skin {name}: {kind} is {most} steps away");
        }
    }
}
