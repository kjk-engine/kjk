//! Clothes, hats and equipment of the hero characters
//! (`character_gen::wardrobe` and `character_gen::dressing`,
//! docs/CLOTHES.md). The tests make small files of their own.

use std::collections::BTreeMap;

use asset_odyssey::model::{MeshIr, ModelIr, NodeIr, SkinIr};
use character_gen::dressing::{self, Hang, Tuck, add_hat, add_outfit, hide, laid, to_mat4};
use character_gen::wardrobe::{
    BodyFile, Hat, Hidden, OutfitFile, OutfitInfo, SlotFile, Tint, checksum, chest_fit, in_order,
    put_on,
};
use glam::{Mat4, Quat, Vec3};
use serde_json::{Value, json};

const NOWHERE: u32 = u32::MAX;

/// Writes a `.kjkgear` file in memory.
#[derive(Default)]
struct Gear {
    data: Vec<u8>,
}

impl Gear {
    fn add(&mut self, numbers: &[u32]) -> Value {
        let at = self.data.len();
        self.data
            .extend(numbers.iter().flat_map(|n| n.to_le_bytes()));
        json!({"at": at, "type": "u4", "shape": [numbers.len()]})
    }

    /// The map of a mesh. `of` has the sources of each triangle.
    fn map(&mut self, mesh: &str, surface: &str, indices: &[u32], of: &[&[u32]]) -> Value {
        assert_eq!(indices.len(), of.len() * 3);
        let mut start = vec![0u32];
        for list in of {
            start.push(start[start.len() - 1] + list.len() as u32);
        }
        json!({
            "mesh": mesh, "surface": surface, "triangles": of.len(), "points": 9,
            "check": checksum(indices), "start": self.add(&start), "of": self.add(&of.concat()),
        })
    }

    fn bytes(self, head: &Value) -> Vec<u8> {
        let mut text = head.to_string().into_bytes();
        while !(text.len() + 12).is_multiple_of(16) {
            text.push(b' ');
        }
        let len = (text.len() as u32).to_le_bytes();
        [b"KJKGEAR1", len.as_slice(), &text, &self.data].concat()
    }
}

/// The triangles of the body's two skin meshes, of its underwear, of the
/// skin of a smaller model, of the shoes and of the trousers.
const SKIN_A: [u32; 9] = [0, 1, 2, 2, 1, 3, 4, 5, 6];
const SKIN_B: [u32; 9] = [2, 1, 0, 3, 4, 5, 6, 7, 8];
const UNDER: [u32; 6] = [0, 2, 1, 1, 2, 3];
const SKIN_LOW: [u32; 6] = [0, 1, 2, 3, 4, 5];
const SHOES: [u32; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];
const TROUSERS: [u32; 6] = [0, 1, 2, 3, 4, 5];

/// A body of six skin triangles. The packer put them into two meshes and in
/// another order. The smaller model has two triangles.
fn body_bytes() -> Vec<u8> {
    let mut gear = Gear::default();
    let full = [
        gear.map("mhr_body", "skin", &SKIN_A, &[&[4], &[0], &[2]]),
        gear.map("mhr_body_p1", "skin", &SKIN_B, &[&[5], &[3], &[1]]),
        gear.map("mhr_underwear", "underwear", &UNDER, &[&[1], &[0]]),
    ];
    let low = [gear.map("mhr_body", "skin", &SKIN_LOW, &[&[0, 1, 2], &[3, 4, 5]])];
    gear.bytes(&json!({
        "version": 1, "kind": "body", "gender": "male", "model": "p_test",
        "surfaces": {"skin": 6, "underwear": 2}, "levels": [full, low, []],
    }))
}

/// What is different between the outfits of these tests.
struct Cloth<'a> {
    name: &'a str,
    layer: &'a str,
    place: &'a str,
    chest_fit: Option<&'a str>,
    indices: &'a [u32],
    skin: &'a [u32],
    underwear: &'a [u32],
    /// Each outfit that can be below, its triangles, and the hidden ones.
    over: &'a [(&'a str, usize, &'a [u32])],
}

fn outfit_bytes(cloth: &Cloth) -> Vec<u8> {
    let mut gear = Gear::default();
    let n = cloth.indices.len() / 3;
    let own: Vec<[u32; 1]> = (0..n as u32).map(|t| [t]).collect();
    let own: Vec<&[u32]> = own.iter().map(<[u32; 1]>::as_slice).collect();
    let mesh = format!("of_{}", cloth.name);
    let level = [gear.map(&mesh, "own", cloth.indices, &own)];
    let outfits: serde_json::Map<String, Value> = (cloth.over.iter())
        .map(|(name, triangles, hidden)| {
            let list = json!({"triangles": triangles, "hide": gear.add(hidden)});
            ((*name).to_string(), list)
        })
        .collect();
    let (skin, underwear) = (gear.add(cloth.skin), gear.add(cloth.underwear));
    gear.bytes(&json!({
        "version": 1, "kind": "outfit", "name": cloth.name, "label": cloth.name,
        "gender": "male", "layer": cloth.layer, "place": cloth.place,
        "chest_fit": cloth.chest_fit, "model": format!("m_{}", cloth.name),
        "bank": format!("{}.mpfbm", cloth.name),
        "tints": [{"name": "cloth", "color": [0.5, 0.4, 0.3]}],
        "meshes": [{"name": mesh, "tint": 0}], "triangles": n,
        "hide": {"skin": skin, "underwear": underwear, "outfits": outfits},
        "lift": {"belt_left": 0.004}, "levels": [level, level, level],
    }))
}

const SHOE: Cloth = Cloth {
    name: "shoes",
    layer: "under",
    place: "feet",
    chest_fit: None,
    indices: &SHOES,
    skin: &[0, 1],
    underwear: &[],
    over: &[],
};

const TROUSER: Cloth = Cloth {
    name: "trousers",
    layer: "middle",
    place: "legs",
    chest_fit: None,
    indices: &TROUSERS,
    skin: &[1, 2, 3],
    underwear: &[0],
    over: &[("shoes", 3, &[2])],
};

fn node(name: &str, parent: Option<usize>, place: [f32; 3]) -> NodeIr {
    let [x, y, z] = place;
    NodeIr {
        name: name.into(),
        parent,
        translation: place,
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: [
            [1.0, 0.0, 0.0, x],
            [0.0, 1.0, 0.0, y],
            [0.0, 0.0, 1.0, z],
            [0.0, 0.0, 0.0, 1.0],
        ],
        animated: true,
    }
}

/// A mesh whose points all lie on different places, tied to the node `bone`.
fn mesh(node: usize, indices: &[u32], bone: usize) -> MeshIr {
    let count = indices.iter().max().map_or(0, |most| *most as usize + 1);
    MeshIr {
        node,
        positions: (0..count)
            .map(|i| [i as f32 * 0.01, (i * i) as f32 * 0.002, 0.03])
            .collect(),
        normals: vec![[0.0, 0.0, 1.0]; count],
        uv1: vec![[0.0; 2]; count],
        uv2: Vec::new(),
        indices: indices.to_vec(),
        texture: Some("cloth".into()),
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
            joints: vec![bone],
            inverse_binds: vec![node_identity()],
            rest_inverse_binds: vec![node_identity()],
            vertex_joints: vec![[0; 4]; count],
            vertex_weights: vec![[1.0, 0.0, 0.0, 0.0]; count],
        }),
        dangly: None,
        referenced: false,
    }
}

fn node_identity() -> [[f32; 4]; 4] {
    node("", None, [0.0; 3]).world
}

fn model(name: &str, nodes: Vec<NodeIr>, meshes: Vec<MeshIr>) -> ModelIr {
    ModelIr {
        id: 0,
        name: name.into(),
        supermodel: None,
        nodes,
        meshes,
        lights: Vec::new(),
        emitters: Vec::new(),
        animations: Vec::new(),
        animation_scale: 1.0,
        affected_by_fog: true,
        refusals: Vec::new(),
        folded: Vec::new(),
        face: None,
    }
}

/// The packed body with a root, two bones and three meshes.
fn body_model() -> ModelIr {
    let mut nodes = vec![
        node("p_test", None, [0.0; 3]),
        node("pelvis_g", Some(0), [0.0, 0.0, 1.0]),
        node("lfoot_g", Some(1), [0.1, 0.0, 0.1]),
    ];
    nodes.extend(["mhr_body", "mhr_body_p1", "mhr_underwear"].map(|n| node(n, Some(0), [0.0; 3])));
    let meshes = vec![mesh(3, &SKIN_A, 1), mesh(4, &SKIN_B, 2), mesh(5, &UNDER, 1)];
    model("p_test", nodes, meshes)
}

/// An outfit's model. It has the bones of the body in another order.
fn outfit_model(name: &str, indices: &[u32]) -> ModelIr {
    let nodes = vec![
        node(&format!("m_{name}"), None, [0.0; 3]),
        node("lfoot_g", Some(2), [0.1, 0.0, 0.1]),
        node("pelvis_g", Some(0), [0.0, 0.0, 1.0]),
        node(&format!("of_{name}"), Some(2), [0.0; 3]),
    ];
    model(&format!("m_{name}"), nodes, vec![mesh(3, indices, 1)])
}

/// A file is read back with all its facts. A damaged file, a file of another
/// kind and a file of a later version are refused, and nothing panics when a
/// file is cut short at any length.
#[test]
fn clothes_files_are_read_and_damaged_ones_refused() {
    let body = BodyFile::from_bytes(&body_bytes()).expect("the body");
    assert_eq!((body.gender.as_str(), body.levels.len()), ("male", 3));
    let bytes = outfit_bytes(&TROUSER);
    let outfit = OutfitFile::from_bytes(&bytes, &body).expect("the trousers");
    let info = &outfit.info;
    assert_eq!(
        (info.model.as_str(), info.place.as_str()),
        ("m_trousers", "legs")
    );
    assert_eq!(info.over, ["shoes"]);
    assert_eq!(info.tint_of("OF_trousers"), Some(0));
    assert_eq!(info.tint_of("mhr_body"), None);
    assert!((info.lift["belt_left"] - 0.004).abs() < 1e-7);

    // The quick look that a list of clothes takes gives the same facts.
    let dir = std::env::temp_dir().join(format!("kjk_clothes_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let (one, two) = (dir.join("trousers.kjkgear"), dir.join("body.kjkgear"));
    std::fs::write(&one, &bytes).expect("written");
    std::fs::write(&two, body_bytes()).expect("written");
    assert_eq!(
        OutfitInfo::of_file(&one).expect("read").as_ref(),
        Some(info)
    );
    assert_eq!(OutfitInfo::of_file(&two).expect("read"), None);
    let _ = std::fs::remove_dir_all(&dir);

    assert!(OutfitFile::from_bytes(&body_bytes(), &body).is_err());
    assert!(BodyFile::from_bytes(&bytes).is_err());
    for end in 0..bytes.len() {
        assert!(
            OutfitFile::from_bytes(&bytes[..end], &body).is_err(),
            "{end}"
        );
    }
    let mut other = bytes.clone();
    other[0] = b'X';
    assert!(OutfitFile::from_bytes(&other, &body).is_err());
    let swap = |from: &str, to: &str| {
        let at = (bytes.windows(from.len()))
            .position(|part| part == from.as_bytes())
            .expect(from);
        let mut bytes = bytes.clone();
        bytes[at..at + from.len()].copy_from_slice(to.as_bytes());
        OutfitFile::from_bytes(&bytes, &body)
    };
    let error = swap("\"version\":1", "\"version\":2").expect_err("a later version");
    assert!(error.contains("version 2"), "{error}");

    // A list that names a triangle which the skin does not have.
    let wrong = Cloth {
        skin: &[6],
        ..TROUSER
    };
    assert!(OutfitFile::from_bytes(&outfit_bytes(&wrong), &body).is_err());
}

/// Skin, underwear and lower clothes lose the triangles that any worn outfit
/// covers, in every mesh that the packer made, and nothing else.
#[test]
fn hidden_triangles_are_joined_over_all_outfits() {
    let body = BodyFile::from_bytes(&body_bytes()).expect("the body");
    let read = |cloth: &Cloth| OutfitFile::from_bytes(&outfit_bytes(cloth), &body).expect("read");
    let (shoes, trousers) = (read(&SHOE), read(&TROUSER));

    let dressed = |worn: &[&OutfitFile]| {
        let mut ir = body_model();
        let places: Vec<_> = (worn.iter())
            .map(|file| {
                let indices: &[u32] = if file.info.name == "shoes" {
                    &SHOES
                } else {
                    &TROUSERS
                };
                let made = outfit_model(&file.info.name, indices);
                (*file, add_outfit(&mut ir, &made).expect("put on"))
            })
            .collect();
        let cut = hide(&mut ir, 0, &body, &places).expect("hidden");
        assert_eq!(cut.notes, Vec::<String>::new());
        (ir, cut)
    };

    // The shoes hide the skin triangles 0 and 1. Triangle 0 is the second one
    // of the first mesh, and triangle 1 is the last one of the second mesh.
    let (ir, cut) = dressed(&[&shoes]);
    assert_eq!((cut.skin, cut.clothes), (2, 0));
    assert_eq!(ir.meshes[0].indices, [0, 1, 2, 4, 5, 6]);
    assert_eq!(ir.meshes[1].indices, [2, 1, 0, 3, 4, 5]);
    assert_eq!(ir.meshes[2].indices, UNDER);
    assert_eq!(ir.meshes[3].indices, SHOES);

    // Both together hide the skin triangles 0 to 3, one of the underwear, and
    // the last triangle of the shoes.
    let (ir, cut) = dressed(&[&shoes, &trousers]);
    assert_eq!((cut.skin, cut.clothes), (5, 1));
    assert_eq!(ir.meshes[0].indices, [0, 1, 2]);
    assert_eq!(ir.meshes[1].indices, [2, 1, 0]);
    assert_eq!(ir.meshes[2].indices, [0, 2, 1]);
    assert_eq!(ir.meshes[3].indices, SHOES[..6]);
    assert_eq!(ir.meshes[4].indices, TROUSERS);
    // Every garment hangs on the body's own bones.
    let skin = ir.meshes[3].skin.as_ref().expect("a skin");
    assert_eq!(ir.nodes[skin.joints[0]].name, "lfoot_g");
    assert_eq!(skin.joints[0], 2);
    assert_eq!(ir.nodes[ir.meshes[3].node].parent, Some(1));

    // A triangle of the smaller model covers three triangles of the skin. It
    // goes only when all three are hidden.
    let low = &body.levels[1][0];
    let hidden = |worn: &[&OutfitFile]| Hidden::of(&body, worn).expect("joined").skin;
    assert_eq!(low.kept(&SKIN_LOW, &hidden(&[&shoes])), SKIN_LOW);
    assert_eq!(
        low.kept(&SKIN_LOW, &hidden(&[&shoes, &trousers])),
        SKIN_LOW[3..]
    );

    // A body that was packed again keeps all its skin, and the person is told.
    let mut ir = body_model();
    ir.meshes[0].indices.swap(0, 3);
    let at = add_outfit(&mut ir, &outfit_model("shoes", &SHOES)).expect("put on");
    let cut = hide(&mut ir, 0, &body, &[(&shoes, at)]).expect("hidden");
    assert_eq!((cut.skin, cut.notes.len()), (1, 1));
    assert_eq!(ir.meshes[0].indices.len(), SKIN_A.len());

    // A mesh that is covered completely keeps one triangle without area.
    let all = read(&Cloth {
        skin: &[0, 1, 2, 3, 4, 5],
        ..TROUSER
    });
    let (ir, cut) = dressed(&[&all]);
    assert_eq!(cut.skin, 7);
    assert_eq!(ir.meshes[0].indices, [0, 0, 0]);

    // Shoes with another number of triangles than the trousers know.
    let other = read(&Cloth {
        indices: &TROUSERS,
        ..SHOE
    });
    assert!(Hidden::of(&body, &[&other, &trousers]).is_err());
}

/// A triangle that is not in our surface is never hidden.
#[test]
fn unknown_triangles_stay() {
    let mut gear = Gear::default();
    let map = gear.map("mhr_body", "skin", &SKIN_A, &[&[0], &[NOWHERE], &[1]]);
    let bytes = gear.bytes(&json!({
        "version": 1, "kind": "body", "gender": "male", "model": "p_test",
        "surfaces": {"skin": 2, "underwear": 0}, "levels": [[map]],
    }));
    let body = BodyFile::from_bytes(&bytes).expect("the body");
    let all = Cloth {
        skin: &[0, 1],
        underwear: &[],
        ..TROUSER
    };
    let all = OutfitFile::from_bytes(&outfit_bytes(&all), &body).expect("read");
    let hidden = Hidden::of(&body, &[&all]).expect("joined");
    assert_eq!(body.levels[0][0].kept(&SKIN_A, &hidden.skin), SKIN_A[3..6]);
}

/// A garment takes the place of the ones that do not go with it. The worn
/// ones are listed from the inside out, and they set the form of the chest.
#[test]
fn clothes_that_do_not_go_together_come_off() {
    let body = BodyFile::from_bytes(&body_bytes()).expect("the body");
    let read = |cloth: &Cloth| {
        let file = OutfitFile::from_bytes(&outfit_bytes(cloth), &body).expect("read");
        file.info
    };
    let suit = |name, fit, over| Cloth {
        name,
        place: "whole body",
        chest_fit: Some(fit),
        over,
        ..TROUSER
    };
    let over_shoes: &[(&str, usize, &[u32])] = &[("shoes", 3, &[2])];
    let coat: &[(&str, usize, &[u32])] = &[("suit", 2, &[]), ("robe", 2, &[]), ("shoes", 3, &[])];
    let all = [
        read(&suit("coat", "supported", coat)),
        read(&suit("robe", "natural", &[])),
        read(&SHOE),
        read(&suit("suit", "supported", over_shoes)),
    ];
    let names = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
    let none = Vec::<String>::new();

    let (worn, gone) = put_on(&all, &[], "coat");
    assert_eq!((&worn, &gone), (&names(&["coat"]), &none));
    let (worn, gone) = put_on(&all, &worn, "shoes");
    assert_eq!((&worn, &gone), (&names(&["shoes", "coat"]), &none));
    let (worn, gone) = put_on(&all, &worn, "suit");
    assert_eq!((&worn, &gone), (&names(&["shoes", "suit", "coat"]), &none));
    assert_eq!(chest_fit(&all, &worn), Some("supported"));
    assert_eq!(chest_fit(&all, &names(&["shoes"])), None);
    // The robe holds the chest in another way than the coat, and it was not
    // fitted over shoes.
    let (worn, gone) = put_on(&all, &worn, "robe");
    assert_eq!(
        (worn, gone),
        (names(&["robe"]), names(&["shoes", "suit", "coat"]))
    );
    // An outfit that is not there changes nothing.
    let (worn, gone) = put_on(&all, &names(&["suit"]), "cape");
    assert_eq!((worn, gone), (names(&["suit"]), none));
    let mixed = names(&["coat", "suit", "shoes", "coat"]);
    assert_eq!(in_order(&all, &mixed), names(&["shoes", "suit", "coat"]));
}

fn near(a: Vec3, b: Vec3, most: f32, what: &str) {
    assert!(a.distance(b) <= most, "{what}: {a} is not {b}");
}

/// The sliders move a hat as one piece: first the size and the tilt around
/// its middle, then the move. The hat lands on the right place of the head
/// model, whose axes are the game's.
#[test]
fn a_hat_follows_the_head() {
    let hat = Hat::from_text(
        &json!({
            "version": 1, "name": "cap", "label": "Cap", "gender": "male", "model": "m_cap",
            "hook": "Head_G", "origin": [0.0, 1.7, 0.02], "middle": [0.0, 1.75, 0.01],
            "channels": {
                "taller": [0.0, 0.1, 0.0, 0.0, 0.0, 0.0, 0.0],
                "wider": [0.0, 0.0, 0.02, 0.0, 0.2, 0.0, 0.1],
                "nod": [0.0, 0.0, 0.0, 0.05, 0.0, 0.0, 0.0],
            },
            "hair": {"long": "long_low"}, "short": "short_low",
        })
        .to_string(),
    )
    .expect("the hat");
    assert_eq!(hat.hair_below("long"), Some("long_low"));
    assert_eq!(hat.hair_below("curls"), Some("short_low"));
    assert_eq!(hat.hair_below(""), None);
    assert!(Hat::from_text(r#"{"version":2}"#).is_err());

    let still = hat.matrix(|_| 0.0);
    near(
        still.transform_point3(Vec3::ONE),
        Vec3::ONE,
        1e-6,
        "no slider",
    );
    let weights = BTreeMap::from([("taller", 0.5), ("wider", 1.0), ("nod", 2.0)]);
    let moved = hat.matrix(|name| weights[name]);
    let middle = Vec3::new(0.0, 1.75, 0.01);
    let shift = Vec3::new(0.0, 0.05, 0.02);
    near(
        moved.transform_point3(middle),
        middle + shift,
        1e-6,
        "the middle",
    );
    // The width grows by 20% and the depth by 10%. The front goes down by 0.1
    // for each metre, and the top goes to the front by as much.
    let side = moved.transform_vector3(Vec3::X);
    near(side, Vec3::new(1.2, 0.0, 0.0), 1e-6, "the side");
    near(
        moved.transform_vector3(Vec3::Y),
        Vec3::new(0.0, 1.0, 0.1),
        1e-6,
        "the top",
    );
    near(
        moved.transform_vector3(Vec3::Z),
        Vec3::new(0.0, -0.1, 1.1),
        1e-6,
        "the front",
    );

    // The head's origin is at the height of 1.6 metres.
    let hook = [0.0, 1.6, 0.03];
    let nodes = vec![
        node("p_head", None, [0.0; 3]),
        node("head_g", Some(0), [0.0, 0.01, 0.05]),
        node("hd_face", Some(0), [0.0; 3]),
    ];
    let mut head = model("p_head", nodes, vec![mesh(2, &SKIN_A, 1)]);
    let shape = model(
        "m_cap",
        vec![
            node("m_cap", None, [0.0; 3]),
            node("cap", Some(0), [0.0, 0.0, 0.1]),
        ],
        vec![mesh(1, &SHOES, 0)],
    );
    let worn = add_hat(&mut head, &hat, &shape).expect("put on");
    assert_eq!(worn.meshes.len(), 1);
    worn.place(moved, hook, &mut head);
    worn.bind(&mut head);
    let made = &head.meshes[1];
    assert!(head.nodes[made.node].name.starts_with("of_"));
    for (p, out) in shape.meshes[0].positions.iter().zip(&made.positions) {
        // The hat's file has X to the right, Y to the front and Z up.
        let on_body = Vec3::new(-p[0], 1.7 + p[2] + 0.1, 0.02 + p[1]);
        let q = moved.transform_point3(on_body);
        let right = Vec3::new(hook[0] - q.x, q.z - hook[2], q.y - hook[1]);
        near(Vec3::from_array(*out), right, 1e-6, "a point of the hat");
    }
    // A normal stays at a right angle to the surface when the hat is wider.
    let up = Vec3::from_array(made.normals[0]);
    assert!((up.length() - 1.0).abs() < 1e-5);
    let turned = |v: Vec3| {
        let v = moved.transform_vector3(v);
        Vec3::new(-v.x, v.z, v.y)
    };
    assert!(up.dot(turned(Vec3::X)).abs() < 1e-5);
    assert!(up.dot(turned(Vec3::Z)).abs() < 1e-5);
    // At rest the bone does not move the hat.
    let skin = made.skin.as_ref().expect("a skin");
    let rest = to_mat4(&head.nodes[1].world) * to_mat4(&skin.inverse_binds[0]);
    let p = Vec3::new(0.1, 0.2, 0.3);
    near(rest.transform_point3(p), p, 1e-6, "the bone at rest");

    let other = Hat {
        hook: "helmet".into(),
        ..hat
    };
    assert!(add_hat(&mut head, &other, &shape).is_err());
}

/// A file with one slot: 25 points of a cylinder that stands upright. Its
/// front looks along Z.
fn slot_text(radius: f32) -> String {
    let mut plane = vec![[0.0f32; 2]];
    for i in -2i8..=2 {
        for k in -2i8..=2 {
            if (i, k) != (0, 0) {
                plane.push([f32::from(i) * 0.01, f32::from(k) * 0.01]);
            }
        }
    }
    let rest: Vec<[f32; 3]> = (plane.iter())
        .map(|[x, y]| [*x, *y, (radius * radius - x * x).sqrt()])
        .collect();
    let n = rest.len();
    let outward: Vec<[f32; 3]> = rest.iter().map(|_| [0.0, 0.0, 0.05]).collect();
    json!({
        "version": 1, "model": "p_test", "bones": ["pelvis_g", "lthigh_g"],
        "slots": {"belt_left": {
            "gap": 0.006, "across_and_up": plane, "rest": rest,
            "bones": vec![[0, 1, 0, 0]; n], "weights": vec![[0.5, 0.5, 0.0, 0.0]; n],
            "moves": {"weight": outward},
        }},
    })
    .to_string()
}

/// A slot turns and moves with the body and with the sliders. No point of
/// the skin lies above the plane that carries the object.
#[test]
fn equipment_stays_on_its_slot() {
    let file = SlotFile::from_text(&slot_text(0.15)).expect("the slots");
    let slot = &file.slots["belt_left"];
    let base = slot.shaped(|_| 0.0);
    let frame = slot.frame(&base, 0.004).expect("a frame");
    near(frame.x_axis.truncate(), Vec3::X, 1e-4, "the side");
    near(frame.y_axis.truncate(), Vec3::Y, 1e-4, "up");
    near(frame.z_axis.truncate(), Vec3::Z, 1e-4, "away");
    let place = Vec3::new(0.0, 0.0, 0.15 + 0.010);
    near(frame.w_axis.truncate(), place, 1e-4, "the place");

    // A heavier body: the slider moves the patch by 5 centimetres.
    let heavy = slot.shaped(|name| if name == "weight" { 1.0 } else { 0.0 });
    let out = slot.frame(&heavy, 0.004).expect("a frame");
    near(
        out.w_axis.truncate(),
        place + 0.05 * Vec3::Z,
        1e-4,
        "the heavy body",
    );

    // Both bones turn in the same way, and the slot turns with them.
    let turn = Mat4::from_rotation_translation(
        Quat::from_euler(glam::EulerRot::XYZ, 0.6, -1.1, 0.4),
        Vec3::new(0.3, -0.2, 1.0),
    );
    let posed = slot.posed(&base, |_| turn);
    let there = slot.frame(&posed, 0.004).expect("a frame");
    for (a, b) in there
        .to_cols_array()
        .iter()
        .zip((turn * frame).to_cols_array())
    {
        assert!((a - b).abs() < 1e-4, "{there} is not {}", turn * frame);
    }
    // Bones that turn against each other bend the patch. Every point still
    // lies below the plane, by the gap at least.
    let bend = |bone: usize| Mat4::from_rotation_x(if bone == 0 { 0.5 } else { -0.5 });
    let posed = slot.posed(&base, bend);
    let there = slot.frame(&posed, 0.0).expect("a frame");
    let (place, out) = (there.w_axis.truncate(), there.z_axis.truncate());
    for p in posed {
        assert!((p - place).dot(out) <= -0.006 + 1e-5);
    }
    assert!(slot.frame(&base[..2], 0.0).is_none());
    let damaged = slot_text(0.15).replace("[0,1,0,0]", "[0,7,0,0]");
    assert!(SlotFile::from_text(&damaged).is_err());
}

/// An object lies with its back on the plane of the slot and its thin side
/// outward. A hilt hangs down from a belt and a rifle points up on a back.
#[test]
fn equipment_lies_flat_on_a_slot() {
    // 30 cm long along X, 4 cm wide along Y and 3 cm thick along Z.
    let corners: Vec<Vec3> = (0..8)
        .map(|i| {
            let at = |bit: i32, low: f32, high: f32| if i >> bit & 1 == 1 { high } else { low };
            Vec3::new(at(0, 0.1, 0.4), at(1, -0.01, 0.03), at(2, 0.2, 0.23))
        })
        .collect();
    for (hang, tip) in [(Hang::Down, -0.15), (Hang::Up, 0.15)] {
        let m = laid(corners.iter().copied(), hang).expect("a matrix");
        assert!(
            (m.determinant() - 1.0).abs() < 1e-5,
            "the object is not mirrored"
        );
        let lying: Vec<Vec3> = corners.iter().map(|p| m.transform_point3(*p)).collect();
        let low = lying.iter().copied().reduce(Vec3::min).expect("points");
        let high = lying.iter().copied().reduce(Vec3::max).expect("points");
        near(low, Vec3::new(-0.02, -0.15, 0.0), 1e-5, "the low corner");
        near(high, Vec3::new(0.02, 0.15, 0.03), 1e-5, "the high corner");
        // The end of the object with the largest X.
        let end = m.transform_point3(Vec3::new(0.4, 0.01, 0.2));
        assert!((end.y - tip).abs() < 1e-5, "{hang:?}: {end}");
    }
    // On a belt the upper end stays 7 cm above the slot, and a short object
    // keeps its middle on it.
    let m = laid(corners.iter().copied(), dressing::hang("belt_left")).expect("a matrix");
    let ends = [0.1, 0.4].map(|x| m.transform_point3(Vec3::new(x, 0.01, 0.2)).y);
    assert!((ends[0] - 0.07).abs() < 1e-5 && (ends[1] + 0.23).abs() < 1e-5);
    let short = corners.iter().map(|p| *p * 0.4);
    let m = laid(short, Hang::Belt).expect("a matrix");
    let middle = m.transform_point3(Vec3::new(0.25, 0.01, 0.2) * 0.4);
    assert!(middle.y.abs() < 1e-5);
    assert_eq!(dressing::hang("thigh_left"), Hang::Down);
    assert_eq!(dressing::hang("back"), Hang::Up);
    // A mask keeps the axes of its model: its front looks away from the face.
    let m = laid(corners.iter().copied(), dressing::hang("face")).expect("a matrix");
    near(m.transform_vector3(Vec3::Y), Vec3::Z, 1e-6, "the front");
    near(m.transform_vector3(Vec3::Z), Vec3::Y, 1e-6, "the top");
    assert!(laid(std::iter::empty(), Hang::Down).is_none());
}

/// The points of a smaller model that lie below cloth move inward, so that
/// the flat triangles of the skin stay below the ones of the cloth. The full
/// model and the uncovered points keep their places.
#[test]
fn covered_points_of_smaller_models_move_inward() {
    // The skin is a strip along X with a point every 10 cm. The underwear
    // covers its first half, 5 mm above it, and the outfit covers the first
    // quarter, 10 mm above it.
    let strip = |node: usize, end: f32, height: f32| {
        let count = 5;
        let positions = (0..2 * count)
            .map(|i| {
                let along = (i / 2) as f32 / (count - 1) as f32 * end;
                [along, if i % 2 == 0 { -0.1 } else { 0.1 }, height]
            })
            .collect();
        let indices: Vec<u32> = (0..2 * count as u32 - 2)
            .flat_map(|i| [i, i + 1, i + 2])
            .collect();
        MeshIr {
            positions,
            ..mesh(node, &indices, 0)
        }
    };
    let made = |name: &str| {
        let mut nodes = vec![node(name, None, [0.0; 3])];
        nodes.extend(["mhr_body", "mhr_underwear", "of_coat"].map(|n| node(n, Some(0), [0.0; 3])));
        // The skin starts 2 cm inside the cloth, so no point is on its edge.
        let mut skin = strip(1, 0.4, 0.0);
        for p in &mut skin.positions {
            p[0] += 0.02;
            p[1] *= 0.5;
        }
        let meshes = vec![skin, strip(2, 0.25, 0.005), strip(3, 0.15, 0.010)];
        model(name, nodes, meshes)
    };
    for (name, step) in [("p_x", 0.0), ("p_x_lod1", 0.004), ("p_x_lod2", 0.008)] {
        let base = made(name);
        let mut now = base.clone();
        let worn = 2..3;
        let tuck = Tuck::find(&base, std::slice::from_ref(&worn));
        assert_eq!(tuck.is_empty(), step == 0.0, "{name}");
        // Only the meshes that the sliders moved are written again.
        tuck.apply(&mut now, &[]);
        assert_eq!(now.meshes[0].positions, base.meshes[0].positions);
        tuck.apply(&mut now, &[0, 1, 2]);
        // The skin's points are at 2, 12, 22, 32 and 42 cm.
        for (i, p) in now.meshes[0].positions.iter().enumerate() {
            let layers = [2.0, 2.0, 1.0, 0.0, 0.0][i / 2];
            assert!(
                (p[2] + step * layers).abs() < 1e-6,
                "{name}: point {i} is {p:?}"
            );
        }
        // The outfit covers the underwear too, and nothing covers the outfit.
        assert!((now.meshes[1].positions[0][2] - 0.005 + step).abs() < 1e-6);
        assert_eq!(now.meshes[1].positions[9], base.meshes[1].positions[9]);
        assert_eq!(now.meshes[2].positions, base.meshes[2].positions);
    }
}

/// A garment gets the colour that was chosen. Its picture is multiplied by
/// the colour divided by the picture's middle colour, and by 4 at most.
#[test]
fn clothes_get_the_chosen_colour() {
    let jeans: Tint =
        serde_json::from_value(json!({"name": "jeans", "color": [0.2, 0.4, 0.5]})).expect("a tint");
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5);
    assert!(near(jeans.dye([0.1, 0.2, 0.25]), [0.5; 3]));
    assert!(near(jeans.dye([1.0; 3]), [4.0, 2.5, 2.0]));
    // The same colour in a darker shade suits the cloth, and red does not.
    assert!(jeans.suits([0.1, 0.2, 0.25]));
    assert!(!jeans.suits([0.7, 0.2, 0.15]));

    let body = BodyFile::from_bytes(&body_bytes()).expect("the body");
    let shoes = OutfitFile::from_bytes(&outfit_bytes(&SHOE), &body).expect("the shoes");
    let mut ir = body_model();
    let at = add_outfit(&mut ir, &outfit_model("shoes", &SHOES)).expect("put on");
    let part = &shoes.info.tints[0];
    dressing::tint(&mut ir, at.clone(), &shoes, |name| {
        (name == part.name).then_some([0.05, 0.1, 0.15])
    });
    assert!(near(
        ir.meshes[at.start].diffuse,
        part.dye([0.05, 0.1, 0.15])
    ));
    assert_eq!(ir.meshes[0].diffuse, [1.0; 3]);
    // Without a colour the cloth is as its picture has it.
    dressing::tint(&mut ir, at.clone(), &shoes, |_| None);
    assert_eq!(ir.meshes[at.start].diffuse, [1.0; 3]);
}
