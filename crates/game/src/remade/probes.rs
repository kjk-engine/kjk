//! Checks of the dressed bodies in memory, of the colours of a person, of the
//! whole skin for a cut, of a cut through a limb, and of what a loading thread
//! makes ahead.

use std::sync::atomic::{AtomicUsize, Ordering};

use asset_odyssey::model::{Matrix, NodeIr, SkinIr};
use sim::probe::{Checks, check};

use super::*;

const STILL: Matrix = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
];

/// A bent strip of skin with `rows` rows of two points, which goes from the
/// first of its bones to the second one.
fn strip(node: usize, joints: [usize; 2], rows: u32) -> MeshIr {
    let at = |row: u32, side: u32| {
        [
            side as f32 * 0.1,
            row as f32 * 0.05,
            0.01 * (row % 3) as f32,
        ]
    };
    let points = || (0..rows).flat_map(|row| [(row, 0), (row, 1)]);
    let share = |row: u32| row as f32 / (rows - 1) as f32;
    MeshIr {
        node,
        positions: points().map(|(row, side)| at(row, side)).collect(),
        normals: points().map(|_| [0.0, 0.0, 1.0]).collect(),
        uv1: points().map(|_| [0.0; 2]).collect(),
        uv2: Vec::new(),
        indices: (0..rows - 1)
            .flat_map(|row| [0, 1, 2, 2, 1, 3].map(|corner| row * 2 + corner))
            .collect(),
        texture: Some("skin".into()),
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
            joints: joints.to_vec(),
            inverse_binds: vec![STILL; 2],
            rest_inverse_binds: vec![STILL; 2],
            vertex_joints: points().map(|_| [0, 1, 0, 0]).collect(),
            vertex_weights: points()
                .map(|(row, _)| [1.0 - share(row), share(row), 0.0, 0.0])
                .collect(),
        }),
        dangly: None,
        referenced: false,
    }
}

fn model(meshes: Vec<MeshIr>) -> ModelIr {
    let node = |name: &str, parent| NodeIr {
        name: name.into(),
        parent,
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        world: STILL,
        animated: true,
    };
    ModelIr {
        name: "p_probe".into(),
        supermodel: None,
        nodes: vec![
            node("p_probe", None),
            node("torso_g", Some(0)),
            node("head_g", Some(1)),
            node("mhr_body_clothed", Some(0)),
        ],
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

pub fn probes() -> Checks {
    let mut checks = vec![
        ("dressed_bodies_are_kept_and_made_once", kept()),
        ("dressed_body_core_joins_the_whole_skin", core()),
        ("dressed_body_metal_is_read_from_the_map", metal()),
        ("skin_slopes_made_ahead_are_the_same", slopes()),
        ("a_named_body_tells_what_it_wears", named()),
        ("limb_cut_is_a_clean_and_closed_line", limb_cut()),
        ("armor_cut_has_one_closed_end", armor_cut()),
        ("hem_cut_covers_the_whole_leg", hem_cut()),
        ("meshes_built_ahead_have_keys_of_their_own", keys()),
        ("a_person_has_colours_of_its_own", colours()),
    ];
    checks.extend(crate::stow_fit::probes());
    checks
}

/// The skin tone and the colour of the underwear come from the file of the
/// person. A file without them keeps the packed colours, and a tone that is no
/// colour is refused.
fn colours() -> Result<String, String> {
    use character_gen::bank::Side::{Body, Head};
    let read = |text: &str| Figure::from_text(text);
    let near = |tone: Option<[f32; 3]>, wanted: [f32; 3]| {
        tone.is_some_and(|tone| tone.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-5))
    };
    let plain = read(r#"{"look": {"underwear": "charcoal"}}"#)?;
    let packed = [Head, Body].map(|side| plain.skin_tone(side));
    let dark = read(r#"{"skin": {"tone": [0.5, 0.5, 0.4]}, "look": {"underwear": "Olive"}}"#)?;
    let darkened = [Head, Body].map(|side| dark.skin_tone(side));
    let keyed = read(
        r#"{"skin": {"tone": [0.5, 0.5, 0.5]}, "look": {"skin_keys": {"skin_tone": [1, 0.8, 0.6]}, "body_keys": {"skin_tone": [0.9, 0.7, 0.5]}}}"#,
    )?;
    let own = [Head, Body].map(|side| keyed.skin_tone(side));
    let worn = dark.underwear("mpfbm_undw");
    let others = [dark.underwear("mpfbm_face"), plain.underwear("mpfbm_undw")];
    let refused = [
        r#"{"skin": {"tone": [-0.1, 1, 1]}}"#,
        r#"{"skin": {"tone": [9, 1, 1]}}"#,
    ]
    .map(|text| read(text).is_err());
    check(
        packed == [None; 2]
            && darkened.iter().all(|tone| near(*tone, [0.5, 0.49, 0.386]))
            && near(own[0], [0.5, 0.4, 0.3])
            && near(own[1], [0.9, 0.7, 0.5])
            && worn.as_deref() == Some("mpfbm_undw_olive")
            && others.iter().all(Option::is_none)
            && refused == [true; 2],
        format!(
            "packed {packed:?}, darker {darkened:?}, with keys {own:?}, underwear {worn:?}, \
             other textures {others:?}, wrong tones refused {refused:?}"
        ),
    )
}

/// The last letter of a body's name is the letter of its item.
fn named() -> Result<String, String> {
    let of = |body| Asked::named(body).map(|asked| (asked.body, asked.letter, asked.armoured));
    let (dressed, plain) = (of("p_carthBB"), of("p_carthba"));
    let others = [of(""), of("p_carth1"), of("\u{e4}")];
    check(
        dressed == Some(("p_carthBa".into(), 'b', true))
            && plain == Some(("p_carthba".into(), 'a', false))
            && others.iter().all(Option::is_none),
        format!("dressed {dressed:?}, plain {plain:?}, names without a letter {others:?}"),
    )
}

/// Several threads that want one body make it once. The body that nobody used
/// for the longest time leaves the memory first. A body that a character still
/// wears is found after that too. An error gives no body.
fn kept() -> Result<String, String> {
    static MADE: AtomicUsize = AtomicUsize::new(0);
    static THINGS: Kept<usize> = Kept::new(2);
    MADE.store(0, Ordering::Relaxed);
    let get = |key: &str| {
        THINGS.get(key.to_string(), || {
            std::thread::sleep(std::time::Duration::from_millis(5));
            Ok(MADE.fetch_add(1, Ordering::Relaxed))
        })
    };
    let first = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..4).map(|_| scope.spawn(|| get("a"))).collect();
        (jobs.into_iter())
            .map(|job| job.join().map_err(|_| "a thread failed".to_string())?)
            .collect::<Result<Vec<_>, _>>()
    })?;
    let once = MADE.load(Ordering::Relaxed) == 1 && first.iter().all(|thing| **thing == 0);
    get("b")?;
    get("a")?;
    get("c")?;
    let left = [THINGS.find("a"), THINGS.find("b"), THINGS.find("c")].map(|thing| thing.is_some());
    let failed = THINGS.get("d".into(), || Err("no".into()));
    let error = failed.is_err() && THINGS.find("d").is_none();
    // The body "a" is no longer in the list, but `first` holds it.
    get("e")?;
    let worn = THINGS
        .find("a")
        .is_some_and(|thing| Arc::ptr_eq(&thing, &first[0]));
    let again = get("a").is_ok_and(|thing| Arc::ptr_eq(&thing, &first[0]));
    check(
        once && left == [true, false, true] && error && worn && again,
        format!(
            "made once {once}, kept after a third one {left:?}, an error {error}, \
             found while worn {worn}, not made again {again}"
        ),
    )
}

/// Two parts of the skin with their bones in another order become one mesh
/// with each bone once. A part without a skin gives none.
fn core() -> Result<String, String> {
    let parts = [strip(3, [1, 2], 4), strip(3, [2, 1], 3)];
    let core = Core::of(&parts).ok_or("no whole skin")?;
    let mesh = &core.mesh;
    let sizes = (
        mesh.positions.len(),
        mesh.indices.len(),
        core.joints.clone(),
    );
    let same = (0..6).all(|point| {
        let part = parts[1].skin.as_ref().expect("a skin");
        let node = |of: &[usize], slot: u16| of[usize::from(slot)];
        (0..2).all(|slot| {
            node(&core.joints, mesh.joints[8 + point][slot])
                == node(&part.joints, part.vertex_joints[point][slot])
        })
    });
    let corners = mesh.indices[18..].iter().min().copied();
    let mut bare = strip(3, [1, 2], 4);
    bare.skin = None;
    let none = Core::of(&[bare]).is_none() && Core::of(&[]).is_none();
    check(
        sizes == (14, 30, vec![1, 2]) && same && corners == Some(8) && none,
        format!("{sizes:?}, bones kept {same}, second part from {corners:?}, none {none}"),
    )
}

/// The green channel tells metal from cloth, also where a texture repeats.
fn metal() -> Result<String, String> {
    let map = Metal {
        size: [2, 2],
        share: vec![0, 255, 200, 90],
    };
    let at = [
        [0.1, 0.1],
        [0.9, 0.1],
        [0.1, 0.9],
        [0.9, 0.9],
        [-0.1, 5.2],
        [1.0, 1.0],
    ];
    let found = at.map(|uv| map.is_at(uv));
    check(
        found == [false, true, true, false, true, false],
        format!("{found:?}"),
    )
}

/// `prepare` and `take` give the slopes that `slopes` makes, for a skin in two
/// parts. A mesh of the same size with other points gets its own.
fn slopes() -> Result<String, String> {
    use crate::skin_slopes::{prepare, slopes, take};
    let mut second = strip(3, [2, 1], 5);
    for point in &mut second.positions {
        point[1] += 0.35;
    }
    let ir = model(vec![strip(3, [1, 2], 8), second]);
    let wanted: Vec<_> = ir.meshes.iter().map(|part| slopes(&ir, part)).collect();
    // Two characters with the same body are on their way.
    for part in ir.meshes.iter().chain(&ir.meshes) {
        prepare(&ir, part);
    }
    let mut other = ir.clone();
    other.meshes[0].positions[3][2] += 0.02;
    let others = take(&other, &other.meshes[0]) == slopes(&other, &other.meshes[0]);
    let same = (0..3)
        .all(|_| (ir.meshes.iter().zip(&wanted)).all(|(part, wanted)| take(&ir, part) == *wanted));
    let some = wanted.iter().all(Option::is_some);
    check(
        some && same && others,
        format!("slopes {some}, the same ahead {same}, another mesh its own {others}"),
    )
}

/// The edge of a cut near the shoulder is a clean line, and the cut is closed.
fn limb_cut() -> Result<String, String> {
    let probe = ragdoll::probes::limb_cut();
    check(probe.pass, probe.measured)
}

/// A limb in armor whose cloth is open below the plates gets one closed end.
fn armor_cut() -> Result<String, String> {
    let probe = ragdoll::probes::armor_cut();
    check(probe.pass, probe.measured)
}

/// A cut through the folded hem of a trouser leg gets one closed end.
fn hem_cut() -> Result<String, String> {
    let probe = ragdoll::probes::hem_cut();
    check(probe.pass, probe.measured)
}

/// The key of a mesh that a loading thread built changes with what it holds and
/// what it is for, and the same mesh in another copy of the model has the same
/// key.
fn keys() -> Result<String, String> {
    use crate::arrival::{Purpose, key};
    use crate::material_maps::SurfaceKind;
    let purpose = Purpose {
        usage: bevy::asset::RenderAssetUsages::default(),
        lightmapped: false,
        flesh: false,
        kind: SurfaceKind::Plain,
    };
    let ir = model(vec![strip(3, [1, 2], 8), strip(3, [2, 1], 5)]);
    let own = key(&ir, &ir.meshes[0], purpose);
    let copy = ir.clone();
    let same = key(&copy, &copy.meshes[0], purpose) == own;
    let mut moved = ir.clone();
    moved.meshes[0].positions[3][2] += 0.001;
    let mut heavier = ir.clone();
    if let Some(skin) = &mut heavier.meshes[0].skin {
        skin.vertex_weights[4] = [0.5, 0.5, 0.0, 0.0];
    }
    let skin = Purpose {
        flesh: true,
        ..purpose
    };
    let others = [
        key(&ir, &ir.meshes[1], purpose),
        key(&moved, &moved.meshes[0], purpose),
        key(&heavier, &heavier.meshes[0], purpose),
        key(&ir, &ir.meshes[0], skin),
    ];
    let differ = others.iter().all(|other| *other != own);
    check(
        same && differ,
        format!("a copy has the same key {same}, others differ {differ}"),
    )
}
