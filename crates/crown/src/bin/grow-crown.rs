//! Grows the crown of one tree.
//!
//! ```text
//! grow-crown --limbs TREE.limbs.json --kind KIND.toml --out TREE.crown
//!            [--sheets ROOM.glb --names a,b,c] [--dome x,y,z,rx,ry,rz,hollow]
//!            [--seed N] [--above METRES]
//! ```
//!
//! `--limbs` holds the middle lines of the trunk and the arms: `nodes`, each
//! with `at`, `radius_m` and `parent` (none or -1 at the foot). `--sheets` and
//! `--names` are the meshes of leaves that the crown takes the place of, from
//! `kjk export-room`. The limbs' file may name where those were tied, as
//! `cards` with a `root` each. `--above` leaves out the nodes below that height, such
//! as the feet of the tree.

use std::collections::HashMap;

use crown::grow::{Limb, Shape, grow};
use crown::shapes::{FORMS, LEAVES, Shapes};
use crown::{Kind, NO_BRANCH};
use glam::{Mat4, Quat, Vec3};
use serde_json::Value;

fn main() {
    if let Err(why) = run() {
        eprintln!("grow-crown: {why}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut given: HashMap<String, String> = HashMap::new();
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let name = word
            .strip_prefix("--")
            .ok_or(format!("{word} is no option"))?;
        given.insert(
            name.to_string(),
            words.next().ok_or(format!("{word} needs a value"))?,
        );
    }
    let need = |name: &str| given.get(name).ok_or(format!("--{name} is missing"));
    let read = |path: &String| std::fs::read(path).map_err(|why| format!("{path}: {why}"));
    let text = |path: &String| {
        read(path).and_then(|b| String::from_utf8(b).map_err(|why| why.to_string()))
    };
    let kind = Kind::parse(&text(need("kind")?)?)?;
    let limbs: Value =
        serde_json::from_str(&text(need("limbs")?)?).map_err(|why| why.to_string())?;
    let above: f32 = given.get("above").map_or(Ok(f32::NEG_INFINITY), |v| {
        v.parse().map_err(|_| "--above is no number")
    })?;
    let seed = match given.get("seed") {
        Some(seed) => seed.parse().map_err(|_| "--seed is no number")?,
        None => limbs["seed"].as_u64().unwrap_or(1),
    };
    // Where the old tree's sheets of leaves were tied.
    let ties: Vec<Vec3> = (limbs["cards"].as_array().into_iter().flatten())
        .filter_map(|card| place_of(&card["root"]))
        .collect();
    let limbs = limbs_of(&limbs, above)?;
    let shape = match given.get("dome") {
        Some(dome) => {
            let v: Vec<f32> = dome.split(',').filter_map(|v| v.parse().ok()).collect();
            let [x, y, z, rx, ry, rz, hollow] = v[..] else {
                return Err("--dome needs seven numbers".into());
            };
            Shape::Dome {
                middle: Vec3::new(x, y, z),
                half: Vec3::new(rx, ry, rz),
                hollow,
            }
        }
        None => {
            let names: Vec<&str> = need("names")?.split(',').collect();
            Shape::Sheets(sheets(&read(need("sheets")?)?, &names)?)
        }
    };
    let crown = grow(&limbs, &ties, &shape, &kind, seed);
    let shapes = Shapes::of(&kind);
    let out = need("out")?;
    std::fs::write(out, crown.write()).map_err(|why| format!("{out}: {why}"))?;

    let own = crown
        .branches
        .iter()
        .filter(|b| b.parent == NO_BRANCH)
        .count();
    let leaves = crown.twigs.len() * LEAVES;
    let area: f32 =
        crown.twigs.iter().map(|t| t.scale * t.scale).sum::<f32>() * shapes.leaf_m2 * LEAVES as f32;
    let (low, high) = (crown.twigs.iter()).fold((Vec3::MAX, Vec3::MIN), |(low, high), t| {
        (low.min(t.at), high.max(t.at))
    });
    let thick = crown.wood.iter().map(|w| w.from_radius).fold(0.0, f32::max);
    println!(
        "{out}: {} branches ({own} from arms), {} pieces of wood, {} twigs",
        crown.branches.len(),
        crown.wood.len(),
        crown.twigs.len()
    );
    let arms: Vec<String> = crown
        .arms
        .iter()
        .map(|arm| format!("{:.1}", arm.long))
        .collect();
    println!(
        "  {} arms of {} m that give way",
        arms.len(),
        arms.join(", ")
    );
    println!(
        "  {leaves} leaves of {area:.0} m2, crown {:.1} by {:.1} by {:.1} m, thickest wood {:.0} mm",
        high.x - low.x,
        high.y - low.y,
        high.z - low.z,
        2000.0 * thick
    );
    let all: Vec<String> = (FORMS.iter().zip(&shapes.lists))
        .map(|(form, list)| format!("{}:{}", form.leaves, list[1] / 3))
        .collect();
    println!(
        "  leaves and triangles of a twig from near to far: {}",
        all.join(" ")
    );
    Ok(())
}

fn place_of(value: &Value) -> Option<Vec3> {
    let v: Vec<f32> = value
        .as_array()?
        .iter()
        .filter_map(|v| v.as_f64().map(|v| v as f32))
        .collect();
    <[f32; 3]>::try_from(v).ok().map(Vec3::from)
}

fn limbs_of(file: &Value, above: f32) -> Result<Vec<Limb>, String> {
    let nodes = file["nodes"]
        .as_array()
        .ok_or("the limbs' file has no nodes")?;
    let mut limbs = Vec::with_capacity(nodes.len());
    for node in nodes {
        limbs.push(Limb {
            at: place_of(&node["at"]).ok_or("a node's place needs three numbers")?,
            radius: node["radius_m"].as_f64().ok_or("a node has no radius")? as f32,
            parent: node["parent"]
                .as_i64()
                .and_then(|p| usize::try_from(p).ok()),
        });
    }
    let count = limbs.len();
    if limbs
        .iter()
        .any(|limb| limb.parent.is_some_and(|parent| parent >= count))
    {
        return Err("a node names a parent that the file does not have".into());
    }
    let low: Vec<bool> = limbs.iter().map(|limb| limb.at.z < above).collect();
    for k in 0..count {
        if low[k] || limbs[k].parent.is_some_and(|parent| low[parent]) {
            limbs[k].parent = None;
        }
    }
    Ok(limbs)
}

/// The triangles of the meshes `names` of a `.glb`, each once, though a sheet
/// may have a second one for its back.
fn sheets(glb: &[u8], names: &[&str]) -> Result<Vec<[Vec3; 3]>, String> {
    let word = |at: usize| {
        (glb.get(at..at + 4))
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
            .ok_or("the .glb ends too early")
    };
    let head = word(12)?;
    let file: Value =
        serde_json::from_slice(glb.get(20..20 + head).ok_or("the .glb ends too early")?)
            .map_err(|why| why.to_string())?;
    let data = &glb[28 + head..];
    // The place of an accessor's first number, its count and its step.
    let view = |accessor: usize, size: usize| -> Option<(usize, usize, usize)> {
        let a = &file["accessors"][accessor];
        let v = &file["bufferViews"][a["bufferView"].as_u64()? as usize];
        let start = v["byteOffset"].as_u64().unwrap_or(0) + a["byteOffset"].as_u64().unwrap_or(0);
        Some((
            start as usize,
            a["count"].as_u64()? as usize,
            v["byteStride"].as_u64().map_or(size, |s| s as usize),
        ))
    };
    let mut triangles = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut found = 0;
    for node in file["nodes"].as_array().ok_or("the .glb has no nodes")? {
        if !node["extras"]["node"]
            .as_str()
            .is_some_and(|name| names.contains(&name))
        {
            continue;
        }
        found += 1;
        let place = placed(node);
        let primitive =
            &file["meshes"][node["mesh"].as_u64().unwrap_or(0) as usize]["primitives"][0];
        let part = |name: &Value, size| name.as_u64().and_then(|a| view(a as usize, size));
        let (at, _, step) =
            part(&primitive["attributes"]["POSITION"], 12).ok_or("a sheet has no corners")?;
        let index = primitive["indices"]
            .as_u64()
            .ok_or("a sheet has no triangles")? as usize;
        let wide = file["accessors"][index]["componentType"].as_u64() == Some(5125);
        let (first, count, _) = view(index, 0).ok_or("a sheet has no triangles")?;
        let real = |at: usize| {
            f32::from_bits(u32::from_le_bytes([
                data[at],
                data[at + 1],
                data[at + 2],
                data[at + 3],
            ]))
        };
        let number = |k: usize| match wide {
            true => real(first + 4 * k).to_bits() as usize,
            false => usize::from(u16::from_le_bytes([
                data[first + 2 * k],
                data[first + 2 * k + 1],
            ])),
        };
        let corner = |k: usize| {
            let at = at + step * number(k);
            place.transform_point3(Vec3::new(real(at), real(at + 4), real(at + 8)))
        };
        for t in 0..count / 3 {
            let triangle = [corner(3 * t), corner(3 * t + 1), corner(3 * t + 2)];
            let mut key = triangle.map(|p| (p * 1000.0).round().as_ivec3().to_array());
            key.sort_unstable();
            if seen.insert(key) {
                triangles.push(triangle);
            }
        }
    }
    if found != names.len() {
        return Err(format!(
            "the .glb has {found} of the {} sheets",
            names.len()
        ));
    }
    Ok(triangles)
}

fn placed(node: &Value) -> Mat4 {
    let list = |name: &str| -> Vec<f32> {
        node[name]
            .as_array()
            .map(|v| {
                v.iter()
                    .filter_map(|v| v.as_f64().map(|v| v as f32))
                    .collect()
            })
            .unwrap_or_else(Vec::new)
    };
    if let Ok(m) = <[f32; 16]>::try_from(list("matrix")) {
        return Mat4::from_cols_array(&m);
    }
    Mat4::from_scale_rotation_translation(
        <[f32; 3]>::try_from(list("scale")).map_or(Vec3::ONE, Vec3::from),
        <[f32; 4]>::try_from(list("rotation")).map_or(Quat::IDENTITY, Quat::from_array),
        <[f32; 3]>::try_from(list("translation")).map_or(Vec3::ZERO, Vec3::from),
    )
}
