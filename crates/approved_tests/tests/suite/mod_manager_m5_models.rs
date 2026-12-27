//! Models and pictures in a mod's folder (mod manager M5, part 1). kjk
//! converts them when a profile loads. The files of a mod come from another
//! person, so each test here also stands for a file that kjk must refuse
//! with a message. The tests at the end open synthetic installs through the
//! game crate, which only the `rig` feature links.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

use fmt_odyssey::mdl::{Mesh, Model, Node};
use fmt_odyssey::mdl_write::GameTarget;
use fmt_odyssey::texture::{PixelFormat, Texture};
use mod_assets::{Converted, Sources, convert_folder, index_folder};
use odyssey_mdl::glb::{GlbDocument, GltfMaterial, GltfNode, GltfSkin};
use odyssey_mdl::mesh_ops::bake_dangly_curved_rim;
use odyssey_mdl::mod_source::{self, Made, ModelFiles, Refusal};
use odyssey_mdl::pack::PackedModel;
use odyssey_mdl::shapes;
use odyssey_mdl::sidecar::{CurvedRimMeta, Sidecar};
use vfs::{DirIndex, Game};

use crate::mod_manager_m1::{Temp, write_files};

/// A `mod.toml` of the mod `id` for `game`.
pub(crate) fn mod_toml(id: &str, game: Game) -> String {
    format!(
        "[mod]\nid = {id:?}\nname = {id:?}\nversion = \"1.0.0\"\ngame = {:?}\nengine_api = \"0.1\"\n\n[capabilities]\nassets = true\n",
        game.key()
    )
}

/// The sidecar of a bench: a seat on two round legs.
pub(crate) const BENCH: &str = r#"
[[shapes]]
name = "seat"
kind = "box"
center = [0.0, 0.0, 0.5]
size = [1.2, 0.4, 0.05]
texture = "bench_wood"

[[shapes]]
name = "leg_left"
kind = "cylinder"
from = [-0.5, 0.0, 0.0]
to = [-0.5, 0.0, 0.475]
radius = 0.04
texture = "bench_metal"

[[shapes]]
name = "leg_right"
kind = "cylinder"
from = [0.5, 0.0, 0.0]
to = [0.5, 0.0, 0.475]
radius = 0.04
texture = "bench_metal"
"#;

/// The document of a `.glb` file with the bench in it.
fn bench() -> GlbDocument {
    let sidecar = Sidecar::for_mod(BENCH, "bench", GameTarget::Kotor1).expect("reads the shapes");
    shapes::document("bench", &sidecar.shapes)
}

pub(crate) fn bench_glb() -> Vec<u8> {
    bench().to_bytes().expect("writes the .glb")
}

/// A picture of `wide` by `high` pixels, each with the see-through value
/// `alpha`.
pub(crate) fn png(wide: u32, high: u32, alpha: u8) -> Vec<u8> {
    let pixel = |x, y| image::Rgba([(x * 7) as u8, (y * 5) as u8, 90, alpha]);
    let picture = image::RgbaImage::from_fn(wide, high, pixel);
    let mut out = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("writes the picture");
    out.into_inner()
}

/// Converts a model with any amount of memory.
pub(crate) fn model_of(
    name: &str,
    files: ModelFiles<'_>,
    game: GameTarget,
) -> Result<Option<PackedModel>, Refusal> {
    mod_source::model(name, files, game, u64::MAX).map(Made::done)
}

/// Converts a picture with any amount of memory.
pub(crate) fn tpc_of(name: &str, png: &[u8], txi: Option<&str>) -> Result<Vec<u8>, Refusal> {
    mod_source::picture(name, png, txi, u64::MAX).map(Made::done)
}

fn model(files: ModelFiles<'_>) -> Result<Option<PackedModel>, Refusal> {
    model_of("bench", files, GameTarget::Kotor2)
}

/// The converted model of `glb`, read again.
fn converted(glb: &GlbDocument, sidecar: Option<&str>) -> Model {
    let bytes = glb.to_bytes().expect("writes the .glb");
    let packed = model(ModelFiles::Glb(&bytes, sidecar))
        .expect("converts")
        .expect("a whole model");
    Model::parse(&packed.mdl, &packed.mdx).expect("reads the converted model")
}

/// The nodes of a model with a mesh, each with its texture.
fn meshes(model: &Model) -> Vec<(&Node, &Mesh)> {
    fn walk<'a>(node: &'a Node, out: &mut Vec<(&'a Node, &'a Mesh)>) {
        out.extend(node.mesh.as_ref().map(|mesh| (node, mesh)));
        node.children.iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    walk(&model.root, &mut out);
    out
}

fn names_and_textures(model: &Model) -> Vec<(String, String)> {
    (meshes(model).into_iter())
        .map(|(node, mesh)| (node.name.clone(), mesh.textures[0].clone()))
        .collect()
}

/// A mod folder in `temp` with `files`, converted into a store of its own.
fn mod_folder(temp: &Temp, files: &[(&str, &[u8])]) -> Converted {
    write_files(
        &temp.0.join("mod"),
        &[("mod.toml", mod_toml("bench", Game::Kotor2).as_bytes())],
    );
    write_files(&temp.0.join("mod"), files);
    convert(temp)
}

fn convert(temp: &Temp) -> Converted {
    let store = store::Store::at(temp.0.join("store"));
    convert_folder(&temp.0.join("mod"), Game::Kotor2, &store).expect("reads the folder")
}

fn rels(done: &Converted) -> Vec<&str> {
    done.files.iter().map(|(rel, _)| rel.as_str()).collect()
}

/// Every file under `dir`, with its size.
fn listing(dir: &Path) -> Vec<(String, u64)> {
    let index = DirIndex::of_mod_folder(dir).expect("reads the folder");
    (index.iter())
        .map(|(rel, path)| (rel.to_string(), fs::metadata(path).expect("a file").len()))
        .collect()
}

/// kjk converts the models and pictures of a mod once and keeps the result
/// in its store. It writes nothing into the mod's folder. When a file
/// changes, kjk converts that file again and no other.
#[test]
fn a_mods_models_and_pictures_become_game_files() {
    let temp = Temp::new("m5-convert");
    let glb = bench_glb();
    let (wood, metal) = (png(256, 256, 255), png(64, 64, 255));
    let done = mod_folder(
        &temp,
        &[
            ("models/bench.glb", &glb),
            ("models/stool.kjkmdl.toml", BENCH.as_bytes()),
            ("textures/Bench_Wood.png", &wood),
            ("textures/bench_wood.txi", b"envmaptexture CM_Baremetal"),
            ("textures/bench_metal.png", &metal),
        ],
    );
    assert_eq!(done.failures, []);
    assert_eq!(done.made, 4);
    let wanted = [
        "override/bench.mdl",
        "override/bench.mdx",
        "override/stool.mdl",
        "override/stool.mdx",
        "override/bench_metal.tpc",
        "override/bench_wood.tpc",
    ];
    assert_eq!(rels(&done), wanted);
    let sources = [
        "models/bench.glb",
        "models/stool.kjkmdl.toml",
        "textures/bench_metal.png",
        "textures/bench_wood.png",
        "textures/bench_wood.txi",
    ];
    assert_eq!(done.sources, sources);
    let folder = listing(&temp.0.join("mod"));
    assert_eq!(folder.len(), 6, "the mod's folder is unchanged: {folder:?}");

    let bytes = |at: usize| fs::read(&done.files[at].1).expect("reads a converted file");
    for at in [0, 2] {
        let model = Model::parse(&bytes(at), &bytes(at + 1)).expect("a KOTOR model");
        assert_eq!(
            names_and_textures(&model),
            [
                ("seat", "bench_wood"),
                ("leg_left", "bench_metal"),
                ("leg_right", "bench_metal")
            ]
            .map(|(name, texture)| (name.to_string(), texture.to_string()))
        );
    }
    let wood = Texture::parse_tpc(&bytes(5)).expect("a KOTOR texture");
    let shine = (
        "envmaptexture".to_string(),
        vec!["CM_Baremetal".to_string()],
    );
    assert_eq!(wood.txi.settings, [shine]);

    assert_eq!(convert(&temp).made, 0, "the second load converts nothing");
    let again = mod_folder(&temp, &[("textures/bench_wood.txi", b"blending additive")]);
    assert_eq!(again.made, 1, "only the changed picture is converted");
}

/// The files that decide whether kjk looks for models at all. A mod without
/// the two folders is not walked, and a folder without a `mod.toml` is not
/// converted.
#[test]
fn a_folder_without_sources_is_left_alone() {
    let store = Temp::new("m5-none-store");
    let store = store::Store::at(store.0.join("store"));
    let manifest = mod_toml("plain", Game::Kotor2);
    for (name, files, looks) in [
        ("none", vec!["mod.toml", "override/a.mdl"], false),
        ("loose", vec!["models/a.kjkmdl.toml"], false),
        ("models", vec!["mod.toml", "Models/a.kjkmdl.toml"], true),
        ("textures", vec!["mod.toml", "textures/a.png"], true),
    ] {
        let temp = Temp::new(&format!("m5-{name}"));
        for file in files {
            write_files(&temp.0, &[(file, manifest.as_bytes())]);
        }
        assert_eq!(mod_assets::may_have_sources(&temp.0), looks, "{name}");
        let done = convert_folder(&temp.0, Game::Kotor2, &store).expect("reads the folder");
        assert_eq!(done.failures.is_empty(), !looks, "{name}");
        // Jedi Academy has other model formats, so its mods are left alone.
        let ja = convert_folder(&temp.0, Game::JediAcademy, &store).expect("reads the folder");
        assert_eq!((ja.files.len(), ja.failures.len()), (0, 0), "{name}");
    }
}

/// A file that the mod already has as a game file wins over its source.
#[test]
fn a_ready_made_file_wins_over_its_source() {
    for (ready, kept) in [
        ("override/bench.mdl", vec!["override/bench_wood.tpc"]),
        ("override/bench.mdx", vec!["override/bench_wood.tpc"]),
        ("bench.mdl", vec!["override/bench_wood.tpc"]),
        ("override/deep/bench.mdl", vec!["override/bench_wood.tpc"]),
        (
            "override/bench_wood.tga",
            vec!["override/bench.mdl", "override/bench.mdx"],
        ),
        (
            "override/bench_wood.tpc",
            vec!["override/bench.mdl", "override/bench.mdx"],
        ),
        (
            "other/bench.mdl",
            vec![
                "override/bench.mdl",
                "override/bench.mdx",
                "override/bench_wood.tpc",
            ],
        ),
    ] {
        let temp = Temp::new("m5-ready");
        let glb = bench_glb();
        let picture = png(8, 8, 255);
        let done = mod_folder(
            &temp,
            &[
                ("models/bench.glb", &glb),
                ("textures/bench_wood.png", &picture),
                (ready, b"the mod's own file"),
            ],
        );
        assert_eq!(rels(&done), kept, "{ready}");
        let index = DirIndex::of_mod_folder(&temp.0.join("mod")).expect("reads the folder");
        let replaced = Sources::of(&index).replaced;
        let named: Vec<&str> = replaced.iter().map(|(_, file)| file.as_str()).collect();
        let in_the_way = !ready.starts_with("other");
        assert_eq!(named, if in_the_way { vec![ready] } else { vec![] });
    }
}

/// A round shape, a box and a ball have the sizes that the file says, and
/// each of their triangles faces outwards.
#[test]
fn shapes_have_their_sizes_and_face_outwards() {
    let shapes = r#"
        [[shapes]]
        kind = "cylinder"
        from = [0.0, 0.0, 1.0]
        to = [2.0, 0.0, 1.0]
        radius = 0.5
        end_radius = 0.0
        sides = 32
        texture = "a"
        [[shapes]]
        kind = "cylinder"
        from = [0.0, 0.0, 0.0]
        to = [0.0, 0.0, -3.0]
        radius = 0.25
        texture = "a"
        [[shapes]]
        kind = "box"
        center = [1.0, 2.0, 3.0]
        size = [2.0, 1.0, 4.0]
        turn = [0.0, 0.0, 90.0]
        texture = "a"
        [[shapes]]
        kind = "ball"
        center = [0.0, 0.0, 5.0]
        radius = 1.0
        sides = 24
        texture = "a"
        repeat = [2.0, 3.0]
    "#;
    let packed = model(ModelFiles::Shapes(shapes))
        .expect("converts")
        .expect("a model");
    let model = Model::parse(&packed.mdl, &packed.mdx).expect("reads the model");
    let wanted: [([f32; 3], [f32; 3], [f32; 3]); 4] = [
        ([0.0, -0.5, 0.5], [2.0, 0.5, 1.5], [0.5, 0.0, 1.0]),
        ([-0.25, -0.25, -3.0], [0.25, 0.25, 0.0], [0.0, 0.0, -1.5]),
        ([0.5, 1.0, 1.0], [1.5, 3.0, 5.0], [1.0, 2.0, 3.0]),
        ([-1.0, -1.0, 4.0], [1.0, 1.0, 6.0], [0.0, 0.0, 5.0]),
    ];
    let found = meshes(&model);
    assert_eq!(found.len(), wanted.len());
    for ((node, mesh), (low, high, middle)) in found.into_iter().zip(wanted) {
        let name = &node.name;
        for axis in 0..3 {
            let along = mesh.positions.iter().map(|place| place[axis]);
            let (least, most) = along.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
            assert!(
                (least - low[axis]).abs() < 1e-3,
                "{name} axis {axis}: {least}"
            );
            assert!(
                (most - high[axis]).abs() < 1e-3,
                "{name} axis {axis}: {most}"
            );
        }
        let middle = glam::Vec3::from(middle);
        assert!(!mesh.faces.is_empty());
        for face in &mesh.faces {
            let [a, b, c] =
                (face.vertices).map(|at| glam::Vec3::from(mesh.positions[usize::from(at)]));
            let normal = (b - a).cross(c - a);
            assert!(normal.length() > 1e-9, "{name} has a face without a size");
            assert!(
                normal.dot((a + b + c) / 3.0 - middle) > 0.0,
                "{name} faces inwards"
            );
        }
        for (place, normal) in mesh.positions.iter().zip(&mesh.normals) {
            let out = glam::Vec3::from(*place) - middle;
            assert!(
                glam::Vec3::from(*normal).dot(out) > -1e-3,
                "{name} is lit from inside"
            );
        }
    }
}

/// The line and the words of the refusal for each mistake in a sidecar.
#[test]
fn a_mistake_in_a_sidecar_names_the_line() {
    let glb = bench_glb();
    let blade = "[[blades]]\nstart = [0.0, 0.0, 0.1]\nlength = 1.0\ntexture = \"w_lsabrered01\"\n";
    let with_glb = [
        (
            "[model]\nname = \"other\"\n",
            Some(2),
            "[model].name is \"other\"",
        ),
        (
            "[model]\ngame = \"k1\"\n",
            Some(2),
            "the mod is for \"tsl\"",
        ),
        ("[modle]\n", Some(1), "unknown table \"modle\""),
        ("[[model]]\n", Some(1), "write the table as [model]"),
        (
            "[model]\nclasification = \"door\"\n",
            Some(2),
            "unknown key \"clasification\"",
        ),
        ("[model]\nname = \n", Some(2), ""),
        (
            "[model]\nclassification = \"chair\"\n",
            None,
            "unknown classification \"chair\"",
        ),
        (
            "[[textures]]\nsource = \"a.png\"\n",
            Some(1),
            "textures folder",
        ),
        (
            "\n[[meshes]]\nnode = \"seat\"\n[[meshes]]\nnode = \"arm\"\n",
            Some(5),
            "names the mesh \"arm\", which the .glb does not have. The file has \"seat\", \"leg_left\", \"leg_right\"",
        ),
        (
            "[[blades]]\nlength = 1.0\n",
            Some(1),
            "number 1: start is missing",
        ),
        (
            "[[blades]]\nstart = [0, 0, 0]\nlength = 90\ntexture = \"a\"\n",
            Some(1),
            "length is 90. It must be between 0.05 and 10 metres",
        ),
        (
            "[[blades]]\nstart = [0, 0, 0]\nlength = nan\ntexture = \"a\"\n",
            Some(1),
            "length must be a number",
        ),
        (
            "[[blades]]\nstart = [0, 0, 0]\nlength = 1\n",
            Some(1),
            "texture is missing",
        ),
        (
            "[[blades]]\nstart = [0, 0, 0]\nlength = 1\ntexture = \"a\"\n[[blades]]\nstart = [0, 0, 0]\nlength = 1\ntexture = \"b\"\n",
            Some(8),
            "use the same texture for all of them",
        ),
        (
            "[[shapes]]\nkind = \"ball\"\ncenter = [0, 0, 0]\nradius = 1\ntexture = \"a\"\n",
            None,
            "Take out the [[shapes]] or the .glb",
        ),
        (
            "[[points]]\nat = [0, 0, 0]\n",
            Some(1),
            "name must have 1 to 31",
        ),
        (
            "[[points]]\nname = \"gun hook\"\nat = [0, 0, 0]\n",
            Some(1),
            "name must have 1 to 31",
        ),
        (
            "[[points]]\nname = \"bullethook\"\n",
            Some(1),
            "at is missing",
        ),
    ];
    // Where the game would not draw a blade as the file says.
    let pointed = |blades: &[([f32; 3], [f32; 3])]| -> String {
        (blades.iter())
            .map(|(start, direction)| {
                format!("[[blades]]\nstart = {start:?}\ndirection = {direction:?}\nlength = 1\ntexture = \"a\"\n")
            })
            .collect()
    };
    let (up, aside) = ([0.0, 0.0, 1.0], [0.0, 1.0, 0.0]);
    let forked = pointed(&[
        ([0.0, 0.03, 0.1], up),
        ([0.0, -0.03, 0.1], [0.0, -0.3, 1.0]),
    ]);
    let sideways = pointed(&[([0.0, 0.0, 0.1], aside)]);
    let through = pointed(&[([0.0, 0.0, 0.1], up), ([0.0, 0.0, -0.8], up)]);
    let too_many = blade.repeat(17);
    let points = "[[points]]\nname = \"a\"\nat = [0, 0, 0]\n".repeat(65);
    let more = [
        (too_many.as_str(), None, "kjk reads at most 16"),
        (points.as_str(), None, "kjk reads at most 64"),
        (
            forked.as_str(),
            Some(8),
            "number 2 and number 1 are both main blades above the hand",
        ),
        (sideways.as_str(), Some(3), "no blade of the hilt is a main"),
        (
            through.as_str(),
            Some(8),
            "number 2 points through the hand",
        ),
    ];
    for (text, line, words) in with_glb.into_iter().chain(more) {
        let refusal = model(ModelFiles::Glb(&glb, Some(text))).expect_err(text);
        assert!(refusal.in_side_file, "{text}: {refusal:?}");
        assert_eq!(refusal.line, line, "{text}: {refusal:?}");
        assert!(refusal.why.contains(words), "{text}: {refusal:?}");
    }

    let ball = "kind = \"ball\"\ncenter = [0, 0, 0]\nradius = 1\ntexture = \"a\"\n";
    let shapes = [
        ("", None, "the file bench.glb is missing"),
        (
            "[model]\nclassification = \"door\"\n",
            None,
            "with [[shapes]]",
        ),
        ("[[shapes]]\n", Some(1), "kind is missing"),
        (
            "[[shapes]]\nkind = \"pyramid\"\n",
            Some(1),
            "no shape \"pyramid\"",
        ),
        (
            "[[shapes]]\nkind = \"ball\"\n",
            Some(1),
            "center is missing",
        ),
        (
            "[[shapes]]\nkind = \"box\"\ncenter = [0, 0]\n",
            Some(1),
            "must have 3 elements",
        ),
        (
            "[[shapes]]\nkind = \"cylinder\"\nfrom = [0, 0, 0]\nto = [0, 0, 0]\nradius = 1\ntexture = \"a\"\n",
            Some(1),
            "the same place",
        ),
    ];
    let odd = [
        ("sides = 1000\n", "sides is 1000"),
        ("size = [1, 1, 1]\n", "a ball does not use \"size\""),
        ("colour = \"red\"\n", "unknown key \"colour\""),
    ]
    .map(|(extra, words)| (format!("\n[[shapes]]\n{ball}{extra}"), words));
    let odd = odd.iter().map(|(text, words)| {
        let line = if words.starts_with("unknown") { 7 } else { 2 };
        (text.as_str(), Some(line), *words)
    });
    for (text, line, words) in shapes.into_iter().chain(odd) {
        let refusal = model(ModelFiles::Shapes(text)).expect_err(text);
        assert!(refusal.in_side_file, "{text}: {refusal:?}");
        assert_eq!(refusal.line, line, "{text}: {refusal:?}");
        assert!(refusal.why.contains(words), "{text}: {refusal:?}");
    }
}

/// A static model needs no sidecar. A hilt and a model with bones or
/// animations need one, and the message has the first lines for it.
#[test]
fn a_model_that_needs_a_sidecar_says_how_to_make_one() {
    let glb = bench();
    let bytes = glb.to_bytes().expect("writes the .glb");
    let of =
        |name: &str, bytes: &[u8]| model_of(name, ModelFiles::Glb(bytes, None), GameTarget::Kotor1);
    assert!(of("bench", &bytes).is_ok_and(|model| model.is_some()));

    let mut with_bones = glb.clone();
    with_bones.root.skins.push(GltfSkin {
        name: None,
        joints: vec![0],
        inverse_bind_matrices: None,
        skeleton: None,
    });
    let mut moving = glb;
    moving
        .root
        .animations
        .push(odyssey_mdl::glb::GltfAnimation {
            name: Some("turn".into()),
            channels: Vec::new(),
            samplers: Vec::new(),
        });
    let bones = with_bones.to_bytes().expect("writes the .glb");
    let moving = moving.to_bytes().expect("writes the .glb");
    for (name, bytes, first_line) in [
        ("w_lghtsbr_601", &bytes, "[[blades]]"),
        ("w_shortsbr_601", &bytes, "[[blades]]"),
        ("w_dblsbr_601", &bytes, "[[blades]]"),
        ("bench", &bones, "[model]"),
        ("bench", &moving, "[model]"),
    ] {
        let why = of(name, bytes).expect_err(name).why;
        assert!(
            why.contains(&format!("the file {name}.kjkmdl.toml is missing")),
            "{why}"
        );
        assert!(why.contains(&format!("\n{first_line}\n")), "{why}");
    }
}

/// A `.glb` that `kjk export-model` made replaces meshes of one of the
/// game's models, so kjk does not convert it. A sidecar beside it makes it a
/// whole model.
#[test]
fn a_file_that_replaces_meshes_is_not_a_model_of_its_own() {
    let plain = bench_glb();
    let marked = |mark: &str, on: &str| {
        // The mark is a custom property, which the builder does not write.
        let mut glb = bench();
        glb.root.nodes[1].name = Some("MARK".into());
        let bytes = glb.to_bytes().expect("writes the .glb");
        let json_end = 20 + u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let json = std::str::from_utf8(&bytes[20..json_end])
            .expect("JSON")
            .trim_end();
        let mut json = match on {
            "node" => json.replace("\"MARK\"", &format!("\"MARK\",\"extras\":{{\"{mark}\":1}}")),
            _ => json.replacen(
                "\"primitives\"",
                &format!("\"extras\":{{\"{mark}\":1}},\"primitives\""),
                1,
            ),
        };
        while json.len() % 4 != 0 {
            json.push(' ');
        }
        let mut out = bytes[..12].to_vec();
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(json.as_bytes());
        out.extend(&bytes[json_end..]);
        let size = out.len() as u32;
        out[8..12].copy_from_slice(&size.to_le_bytes());
        out
    };
    for (bytes, whole) in [
        (plain, true),
        (marked("kjk_index", "node"), false),
        (marked("kjk_add", "node"), false),
        (marked("kjk_walkmesh", "mesh"), false),
        (marked("author", "node"), true),
        (marked("author", "mesh"), true),
    ] {
        assert_eq!(mod_assets::is_whole_model(&bytes), whole);
        let alone = model(ModelFiles::Glb(&bytes, None)).expect("reads the file");
        assert_eq!(alone.is_some(), whole);
        let named = model(ModelFiles::Glb(&bytes, Some(""))).expect("reads the file");
        assert!(named.is_some());

        let temp = Temp::new("m5-replace");
        let done = mod_folder(&temp, &[("models/bench.glb", &bytes)]);
        assert_eq!(
            (done.files.len(), done.failures.len()),
            (if whole { 2 } else { 0 }, 0)
        );
        let index = DirIndex::of_mod_folder(&temp.0.join("mod")).expect("reads the folder");
        assert_eq!(Sources::of(&index).has_models(), whole);
    }
    assert!(!mod_assets::is_whole_model(b"damaged"));
}

/// The names that a modelling program allows and KOTOR does not: no name, one
/// name twice, a long name and other letters. No mesh is lost, and a sidecar
/// still finds the mesh that it names.
#[test]
fn odd_names_of_meshes_become_plain_ones() {
    let mut glb = bench();
    let long = "a".repeat(90);
    let named = |glb: &mut GlbDocument, names: [Option<&str>; 3]| {
        for (node, name) in glb.root.nodes[1..].iter_mut().zip(names) {
            node.name = name.map(str::to_string);
        }
    };
    named(&mut glb, [None, Some("Bänk"), Some("Bänk")]);
    let names = |model: &Model| -> Vec<String> {
        meshes(model)
            .iter()
            .map(|(node, _)| node.name.clone())
            .collect()
    };
    assert_eq!(names(&converted(&glb, None)), ["node_1", "b_nk", "b_nk_2"]);
    named(&mut glb, [Some("bench"), Some(&long), Some(" leg ")]);
    let sidecar = "[[meshes]]\nnode = \" leg \"\nbitmap = \"gold\"\n";
    let model = converted(&glb, Some(sidecar));
    assert_eq!(names(&model), ["bench_2", &long[..56], "leg"]);
    let textures: Vec<&str> = meshes(&model)
        .iter()
        .map(|(_, mesh)| mesh.textures[0].as_str())
        .collect();
    assert_eq!(textures, ["bench_wood", "bench_metal", "gold"]);
}

/// A KOTOR mesh has one texture. A mesh with several materials becomes one
/// mesh for each of them.
#[test]
fn each_material_of_a_mesh_becomes_a_mesh() {
    let mut glb = bench();
    let parts: Vec<_> = (glb.root.meshes.iter())
        .flat_map(|mesh| mesh.primitives.clone())
        .collect();
    glb.root.meshes[0].primitives = parts;
    glb.root.nodes.truncate(2);
    glb.root.nodes[0].children = vec![1];
    glb.root.materials[2] = GltfMaterial {
        name: Some("bench_gold".into()),
        pbr_metallic_roughness: None,
        double_sided: None,
    };
    let pairs = |model: &Model| -> Vec<(String, String)> { names_and_textures(model) };
    let wanted = [
        ("seat", "bench_wood"),
        ("seat_2", "bench_metal"),
        ("seat_3", "bench_gold"),
    ];
    let owned = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
        (pairs.iter())
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    assert_eq!(pairs(&converted(&glb, None)), owned(&wanted));
    let one = converted(
        &glb,
        Some("[[meshes]]\nnode = \"seat\"\nbitmap = \"gold\"\n"),
    );
    assert_eq!(pairs(&one), owned(&[("seat", "gold")]));
    let faded = converted(
        &glb,
        Some("[[meshes]]\nnode = \"seat\"\nself_illum = [1, 0, 0]\n"),
    );
    assert_eq!(pairs(&faded), owned(&wanted));
    let glows = meshes(&faded)
        .iter()
        .all(|(node, _)| !node.controllers.is_empty());
    assert!(glows, "each mesh keeps what the sidecar says about it");
}

/// How kjk stores a picture, by its size and whether it has see-through
/// parts.
#[test]
fn pictures_are_stored_by_size_and_alpha() {
    for (wide, high, alpha, format) in [
        (64, 64, 255, PixelFormat::Rgb8),
        (128, 128, 90, PixelFormat::Rgba8),
        (256, 128, 255, PixelFormat::Dxt1),
        (256, 256, 90, PixelFormat::Dxt5),
        (300, 201, 255, PixelFormat::Rgb8),
        (300, 201, 90, PixelFormat::Rgba8),
        (1, 1, 255, PixelFormat::Rgb8),
    ] {
        let tpc = tpc_of("bench", &png(wide, high, alpha), None).expect("converts");
        let texture = Texture::parse_tpc(&tpc).expect("a KOTOR texture");
        assert_eq!(
            (texture.width(), texture.height(), texture.format),
            (wide as usize, high as usize, format),
            "{wide} x {high}, alpha {alpha}"
        );
    }
    let why = tpc_of("bench", &png(2050, 16, 255), None)
        .expect_err("too long")
        .why;
    assert!(why.contains("multiple of 4"), "{why}");
}

/// Names that the game cannot find a file by.
#[test]
fn a_name_that_the_game_cannot_use_is_refused() {
    let picture = png(4, 4, 255);
    for (name, good) in [
        ("w_lghtsbr_601", true),
        ("a", true),
        ("abcdefghijklmnop", true),
        ("abcdefghijklmnopq", false),
        ("", false),
        ("my bench", false),
        ("bänk", false),
        ("bench-2", false),
    ] {
        let glb = bench_glb();
        let model = model_of(
            name,
            ModelFiles::Glb(
                &glb,
                Some("[[blades]]\nstart = [0,0,0]\nlength = 1\ntexture = \"a\"\n"),
            ),
            GameTarget::Kotor1,
        );
        assert_eq!(model.is_ok(), good, "{name:?}");
        assert_eq!(tpc_of(name, &picture, None).is_ok(), good, "{name:?}");
    }
}

/// A damaged file ends in a message. The test cuts the file at many places
/// and changes single bytes. It calls the converter without the guard that
/// catches a crash, so a crash fails the test.
#[test]
fn damaged_files_end_in_a_message() {
    let glb = bench_glb();
    let picture = png(40, 40, 90);
    let blade = "[[blades]]\nstart = [0, 0, 0]\nlength = 1\ntexture = \"a\"\n";
    for at in (0..glb.len()).step_by(7) {
        assert!(
            model(ModelFiles::Glb(&glb[..at], None)).is_err(),
            "cut at {at}"
        );
    }
    for at in (0..picture.len() - 12).step_by(3) {
        let cut = tpc_of("bench", &picture[..at], None);
        assert!(cut.is_err(), "cut at {at}");
    }
    let mut state = 7u32;
    let mut random = || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) as usize
    };
    for _ in 0..4_000 {
        let mut broken = glb.clone();
        for _ in 0..=random() % 3 {
            let at = random() % broken.len();
            broken[at] = random() as u8;
        }
        // Either answer is fine. The converter must not crash.
        let _ = model(ModelFiles::Glb(&broken, Some(blade)));
        let mut broken = picture.clone();
        let at = random() % broken.len();
        broken[at] = random() as u8;
        let _ = tpc_of("bench", &broken, None);
        let mut text = BENCH.as_bytes().to_vec();
        let at = random() % text.len();
        text[at] = b" \"[]=.-9x\n"[random() % 10];
        let _ = model(ModelFiles::Shapes(
            std::str::from_utf8(&text).expect("ASCII"),
        ));
    }
}

/// A skin with `joints` joints, which are all the same node.
fn skin_of(joints: usize) -> GltfSkin {
    GltfSkin {
        name: None,
        joints: vec![1; joints],
        inverse_bind_matrices: None,
        skeleton: None,
    }
}

/// The time to find the top edge of a piece of cloth depends on how many
/// vertices it has, and not on how close to each other they are. One mesh of
/// this size took 82 seconds before.
#[test]
fn cloth_with_all_its_vertices_in_one_place_is_quick() {
    const VERTICES: usize = 65_535;
    let place = |at: usize| [(at % 100) as f32 * 1e-4, 0.0, at as f32 * 1e-4];
    let places: Vec<[f32; 3]> = (0..VERTICES).map(place).collect();
    let rim = CurvedRimMeta {
        width_axis: 'x',
        pin_rim_m: 0.012,
        ramp_frac: 0.25,
        max_freedom: 0.94,
        min_comp_verts: 1,
    };
    let start = std::time::Instant::now();
    let stiff = bake_dangly_curved_rim(&places, &[], glam::DMat4::IDENTITY, &rim);
    assert!(
        start.elapsed().as_secs() < 5,
        "it took {:?}",
        start.elapsed()
    );
    // The lowest vertex swings the most, and the highest one does not move.
    assert!(stiff[0] > 0.0 && stiff[0] < 50.0, "{}", stiff[0]);
    assert_eq!(stiff[VERTICES - 1], 0.0);
}

/// Conversions on several threads take their memory from one amount. One that
/// needs more than is free waits, and one that needs more than there is ends
/// in a message.
#[test]
fn conversions_wait_for_memory() {
    use std::sync::atomic::{AtomicU64, Ordering};
    let memory = mod_assets::memory::Memory::new(100);
    let (now, most) = (AtomicU64::new(0), AtomicU64::new(0));
    std::thread::scope(|scope| {
        for bytes in [60, 50, 40, 30, 70, 100, 10, 20] {
            let (memory, now, most) = (&memory, &now, &most);
            scope.spawn(move || {
                for _ in 0..200 {
                    let _held = memory.hold(bytes).expect("there is that much");
                    let used = now.fetch_add(bytes, Ordering::SeqCst) + bytes;
                    most.fetch_max(used, Ordering::SeqCst);
                    std::thread::yield_now();
                    now.fetch_sub(bytes, Ordering::SeqCst);
                }
            });
        }
    });
    assert!(most.into_inner() <= 100);
    assert!(memory.hold(100).is_ok(), "all of it is free again");
    let why = memory.hold(101).err().expect("more than there is");
    assert!(why.contains("MB of memory"), "{why}");
}

/// The converted files take a limited amount of the disk. When kjk converts
/// something new, it removes the files that nobody used for a day, the oldest
/// first, and what a stopped program did not finish.
#[test]
fn old_converted_files_go_away() {
    const HOUR: u64 = 60 * 60;
    // Each file has a name, its size in GB, the hours since its last use, and
    // whether it stays.
    let small: &[(&str, u64, u64, bool)] = &[
        ("aa/oldest", 3, 72, false),
        ("aa/older", 2, 48, false),
        ("bb/kept", 1, 47, true),
        ("bb/in_use", 2, 23, true),
        ("bb/stopped.1-1.kjk-tmp", 0, 2, false),
        ("bb/written_now.1-2.kjk-tmp", 0, 0, true),
    ];
    // Files of the last day stay, even when they are too large together.
    let large: &[(&str, u64, u64, bool)] = &[
        ("aa/older", 1, 25, false),
        ("bb/in_use", 5, 23, true),
        ("bb/new", 5, 1, true),
    ];
    let temp = Temp::new("m5-store");
    for (store, files) in [("small", small), ("large", large)] {
        let temp = Temp(temp.0.join(store));
        let kind = temp.0.join("store").join(mod_assets::STORE_KIND);
        // The files have a size, but no bytes on the disk.
        for &(name, gigabytes, hours, _) in files {
            write_files(&kind, &[(name, b"")]);
            let file = (fs::File::options().write(true).open(kind.join(name))).expect("opens it");
            file.set_len(gigabytes << 30).expect("sets its size");
            let used = SystemTime::now() - Duration::from_secs(hours * HOUR);
            file.set_modified(used).expect("sets its time");
        }
        let done = mod_folder(&temp, &[("textures/new.png", &png(8, 8, 255))]);
        assert_eq!(done.made, 1);
        for &(name, .., stays) in files {
            assert_eq!(kind.join(name).exists(), stays, "{store}: {name}");
        }
        assert!(done.files[0].1.is_file(), "the new file stays");
    }

    // A write that stops halfway, such as on a full disk, leaves no file.
    let folder = temp.0.join("full");
    let full = store::write_atomically_with(&folder.join("texture"), |file| {
        std::io::Write::write_all(file, b"half")?;
        Err(std::io::ErrorKind::StorageFull.into())
    });
    assert!(full.is_err());
    assert_eq!(fs::read_dir(&folder).expect("the folder").count(), 0);
}

/// A file can ask for far more memory than its size suggests. kjk refuses it
/// before it takes that memory.
#[test]
fn files_that_ask_for_too_much_are_refused() {
    let glb = bench_glb();
    type Change = fn(&mut GlbDocument);
    let changes: [(&str, Change); 14] = [
        ("a list has more than 8192 entries", |glb| {
            glb.root.nodes.resize_with(9_000, GltfNode::default);
        }),
        ("a list has more than 8192 entries", |glb| {
            // A skin with far more joints than the model has nodes.
            let mut skin = skin_of(1);
            skin.joints = vec![1; 30_000];
            glb.root.skins.push(skin);
        }),
        ("a list has more than 8192 entries", |glb| {
            glb.root.skins.resize_with(9_000, || skin_of(1));
        }),
        ("joints in its skins", |glb| {
            glb.root.skins.resize_with(100, || skin_of(8_000));
        }),
        ("matrices for its 1 joints", |glb| {
            let mut skin = skin_of(1);
            skin.inverse_bind_matrices = Some(0);
            glb.root.accessors[0].count = 500_000;
            glb.root.skins.push(skin);
        }),
        ("vertices", |glb| {
            let node = glb.root.nodes[1].clone();
            glb.root.accessors[0].count = 4_000_000_000;
            glb.root.nodes.push(node);
        }),
        ("vertices", |glb| {
            // One mesh drawn by thousands of nodes.
            let node = glb.root.nodes[2].clone();
            glb.root.nodes.extend(std::iter::repeat_n(node, 8_000));
            let vertices = glb.root.meshes[1].primitives[0].attributes["POSITION"];
            glb.root.accessors[vertices].count = 1_000;
        }),
        ("parts of meshes", |glb| {
            let part = glb.root.meshes[0].primitives[0].clone();
            glb.root.meshes[0].primitives = vec![part.clone(); 40_000];
            glb.root.meshes[1].primitives = vec![part; 40_000];
            glb.root.accessors[0].count = 0;
        }),
        ("materials", |glb| {
            let part = glb.root.meshes[0].primitives[0].clone();
            let parts = (0..100).map(|material| odyssey_mdl::glb::GltfPrimitive {
                material: Some(material),
                ..part.clone()
            });
            glb.root.meshes[0].primitives = parts.collect();
        }),
        ("above it", |glb| {
            // A chain of nodes that is far too deep.
            for at in 4..604 {
                glb.root.nodes.push(GltfNode {
                    children: vec![at + 1],
                    ..GltfNode::default()
                });
            }
            glb.root.nodes.push(GltfNode::default());
        }),
        ("circle", |glb| {
            glb.root.nodes[1].children = vec![2];
            glb.root.nodes[2].children = vec![1];
            glb.root.nodes[0].children = vec![3];
        }),
        ("two nodes", |glb| glb.root.nodes[1].children = vec![2]),
        ("names mesh 90", |glb| glb.root.nodes[1].mesh = Some(90)),
        ("metres of the origin", |glb| {
            glb.root.nodes[1].scale = Some([1e9; 3]);
        }),
    ];
    for (words, change) in changes {
        let mut glb = bench();
        change(&mut glb);
        let bytes = glb.to_bytes().expect("writes the .glb");
        let refusal = model(ModelFiles::Glb(&bytes, Some("[model]\n"))).expect_err(words);
        assert!(refusal.why.contains(words), "{words}: {refusal:?}");
    }

    // A sidecar can add nodes too.
    let node = |at: usize| format!("[[nodes]]\nname = \"node_{at}\"\n");
    for (nodes, words) in [
        (10_000, "10000 [[nodes]] tables. kjk reads at most 8192"),
        // The model's own nodes come on top of these.
        (8_190, "nodes. kjk reads at most 8192"),
    ] {
        let sidecar: String = (0..nodes).map(node).collect();
        for sidecar in [format!("{sidecar}{BENCH}"), sidecar] {
            let files = match sidecar.contains("[[shapes]]") {
                true => ModelFiles::Shapes(&sidecar),
                false => ModelFiles::Glb(&glb, Some(&sidecar)),
            };
            let refusal = model(files).expect_err(words);
            assert!(refusal.why.contains(words), "{words}: {refusal:?}");
        }
    }

    // The header of a picture that would need 14 GB.
    let mut huge = png(4, 4, 255);
    huge[16..20].copy_from_slice(&60_000u32.to_be_bytes());
    huge[20..24].copy_from_slice(&60_000u32.to_be_bytes());
    assert!(tpc_of("bench", &huge, None).is_err());

    // Windows can reserve the full file on set_len. Exceed the 64 MiB
    // source limit there without requiring a 900 GiB volume.
    let png_size = if cfg!(windows) {
        65u64 << 20
    } else {
        900 << 30
    };
    let temp = Temp::new("m5-huge");
    for (name, size) in [
        ("models/a.glb", 65u64 << 20),
        ("models/b.kjkmdl.toml", 5 << 20),
        ("textures/c.png", png_size),
    ] {
        write_files(&temp.0.join("mod"), &[(name, b"")]);
        let file = fs::File::options()
            .write(true)
            .open(temp.0.join("mod").join(name));
        file.and_then(|file| file.set_len(size))
            .expect("makes a large file");
    }
    let done = mod_folder(&temp, &[]);
    assert_eq!(done.failures.len(), 3, "{:?}", done.failures);
    for failure in &done.failures {
        assert!(failure.why.contains("the file is too large"), "{failure}");
    }
}

/// One broken file leaves the other files of the mod in place, and the
/// failure names the file and the line.
#[test]
fn a_broken_file_leaves_the_others_in_place() {
    let temp = Temp::new("m5-broken");
    let glb = bench_glb();
    let done = mod_folder(
        &temp,
        &[
            ("models/bench.glb", &glb),
            ("models/cut.glb", &glb[..200]),
            ("models/typo.glb", &glb),
            ("models/typo.kjkmdl.toml", b"[model]\n\nclas = 1\n"),
            ("models/latin.glb", &glb),
            ("models/latin.kjkmdl.toml", b"# \xe5\n"),
            ("models/old.fbx", b""),
            ("textures/photo.jpg", b""),
            ("textures/alone.txi", b""),
        ],
    );
    assert_eq!(rels(&done), ["override/bench.mdl", "override/bench.mdx"]);
    let said: Vec<String> = done.failures.iter().map(ToString::to_string).collect();
    assert!(
        said[0].starts_with("models/cut.glb: the file is not a whole .glb file"),
        "{said:?}"
    );
    assert_eq!(
        said[1],
        "models/latin.kjkmdl.toml: it is not a UTF-8 text file"
    );
    assert!(
        said[2].starts_with("models/typo.kjkmdl.toml: line 3: unknown key \"clas\" in [model]"),
        "{said:?}"
    );
    assert_eq!(said.len(), 3);
    let index = DirIndex::of_mod_folder(&temp.0.join("mod")).expect("reads the folder");
    let unused: Vec<String> = (Sources::of(&index).unused.iter())
        .map(|unused| unused.file.clone())
        .collect();
    assert_eq!(
        unused,
        ["models/old.fbx", "textures/alone.txi", "textures/photo.jpg"]
    );
}

/// Every computer converts a file to the same bytes, because co-op compares
/// mods by their bytes. When this hash changes on purpose,
/// `mod_source::VERSION` must go up.
#[test]
fn every_computer_converts_to_the_same_bytes() {
    let mut glb = bench();
    glb.root.nodes[1].rotation = Some([0.1, 0.3, -0.2, 0.9]);
    glb.root.nodes[2].translation = Some([0.123, 4.567, -8.9]);
    glb.root.nodes[2].scale = Some([1.1, 0.7, 1.3]);
    let glb = glb.to_bytes().expect("writes the .glb");
    let sidecar = "[[blades]]\nstart = [0.0, 0.0, 0.1]\nlength = 1.1\ntexture = \"w_lsabrered01\"\n\
                   [[blades]]\nstart = [0.01, 0.02, 0.1]\ndirection = [0.3, 1.0, 0.2]\nlength = 0.31\ntexture = \"w_lsabrered01\"\n[[meshes]]\nnode = \"seat\"\ntangentspace = true\n\
                   [[meshes]]\nnode = \"leg_left\"\nkind = \"dangly\"\ndangly_curved_rim = { min_comp_verts = 1 }\n";
    let mut hash = blake3::Hasher::new();
    for game in [GameTarget::Kotor1, GameTarget::Kotor2] {
        for files in [
            ModelFiles::Glb(&glb, Some(sidecar)),
            ModelFiles::Shapes(BENCH),
        ] {
            let packed = model_of("bench", files, game).expect("converts");
            let packed = packed.expect("a model");
            hash.update(&packed.mdl).update(&packed.mdx);
        }
    }
    for (side, alpha) in [(64, 255), (256, 255), (256, 77)] {
        let picture = png(side, side, alpha);
        hash.update(&tpc_of("bench", &picture, Some("decal 1")).expect("converts"));
    }
    assert_eq!(mod_source::VERSION, 3);
    assert_eq!(
        hash.finalize().to_hex().as_str(),
        "eaadf0b5b51a3477a586ca2b25e35ebf45002569bca27620c273375839dbe183"
    );
}

/// A mod with a model of its own changes what the simulation can touch, so
/// co-op players must have the same one. So does a picture whose settings make
/// it glow. A mod with only other pictures, or with a file that replaces drawn
/// meshes, does not. The answer is the same before and after kjk converts the
/// files, and for the mod's package.
#[test]
fn a_mod_with_a_model_changes_the_simulation() {
    let glb = bench_glb();
    let picture = png(8, 8, 255);
    let png = ("textures/bench.png", &picture[..]);
    let glow = (
        "textures/bench.txi",
        &b"\xef\xbb\xbfblending additive\r\n"[..],
    );
    type Case<'a> = (&'a str, &'a [(&'a str, &'a [u8])], bool);
    let cases: [Case; 6] = [
        ("a model", &[("models/bench.glb", &glb)], true),
        (
            "shapes",
            &[("models/bench.kjkmdl.toml", BENCH.as_bytes())],
            true,
        ),
        ("a picture", &[png], false),
        ("a picture that glows", &[png, glow], true),
        (
            "settings",
            &[png, ("textures/bench.txi", b"decal 1")],
            false,
        ),
        (
            "a ready file",
            &[png, glow, ("override/bench.tga", b"")],
            false,
        ),
    ];
    for (file, files, affects) in cases {
        let temp = Temp::new("m5-impact");
        mod_folder(&temp, files);
        let root = temp.0.join("mod");
        let manifest = record::ModManifest::from_file(&root.join("mod.toml")).expect("a manifest");
        let store = store::Store::at(temp.0.join("store"));
        let index = index_folder(&root, Game::Kotor2, &store).expect("reads the folder");
        for index in [None, Some(&index)] {
            let impact =
                record::classify_mod_sim_impact_with_stock(&manifest, &root, None, index, None);
            assert_eq!(impact.is_sim_affecting(), affects, "{file}");
        }
        // Without the game, kjk cannot compare the settings with the game's.
        let settings = files.iter().any(|(name, _)| name.ends_with(".txi"));
        assert_eq!(
            record::mod_has_txi_or_tpc_files(&manifest, &root),
            settings && file != "a ready file",
            "{file}"
        );
    }
}

#[cfg(feature = "rig")]
mod game {
    use std::path::PathBuf;
    use std::sync::Arc;

    use fmt_odyssey::ResType;
    use kjk::cli_mod::{OutputFormat, exec_check_with_discovery};
    use kjk::cli_mod_pkg::{PackCompression, exec_build, exec_pack_with_discovery};
    use kjk_game::installs::{self, Install};
    use kjk_game::profile::LoadedProfile;
    use mod_manager::issues;
    use record::trust::{TofuStore, TrustRing};
    use serde_json::Value;
    use vfs::Discovery;
    use vfs::profile::{LayerKind, Profile, ProfileLayer};

    use super::super::mod_manager_m1::game_profiles::discovery;
    use super::*;

    const PICTURE: &str = "textures/bench_wood.png";
    const MODEL: &str = "models/bench.kjkmdl.toml";

    /// The mod folder `name` in `temp` with the bench and its picture.
    fn bench_mod(temp: &Temp, name: &str) -> PathBuf {
        let root = temp.0.join(name);
        write_files(
            &root,
            &[
                ("mod.toml", mod_toml("bench", Game::Kotor2).as_bytes()),
                (MODEL, BENCH.as_bytes()),
                (PICTURE, &png(64, 64, 255)),
            ],
        );
        root
    }

    /// Opens KOTOR II with a profile of the one mod at `path`.
    fn open(temp: &Temp, discovery: &Discovery, path: &Path, hidden: &[&str]) -> Arc<Install> {
        let mut profile = Profile::stock("Test", Game::Kotor2);
        profile.layers.push(ProfileLayer {
            name: "bench".into(),
            kind: if path.is_dir() {
                LayerKind::ModFolder
            } else {
                LayerKind::KjkMod
            },
            path: Some(path.to_path_buf()),
            namespace: None,
            enabled: true,
            hidden_files: hidden.iter().map(ToString::to_string).collect(),
        });
        let (ring, pins) = (TrustRing::default(), TofuStore::default());
        let loaded = LoadedProfile::from_profile_with_trust(profile, Some(&temp.0), &ring, &pins)
            .expect("loads the profile");
        let store = store::Store::at(temp.0.join("store"));
        installs::open_with_profile_in_store(discovery, Game::Kotor2, &loaded, None, &store)
            .expect("opens the install")
    }

    /// The bytes of the bench's files as the game finds them.
    fn found(install: &Install) -> [Option<Vec<u8>>; 3] {
        let base = install.base().expect("the install's resolver");
        [
            ("bench", ResType::MDL),
            ("bench", ResType::MDX),
            ("bench_wood", ResType::TPC),
        ]
        .map(|(name, kind)| {
            let file = base.find(name, kind)?;
            Some(file.location.read().expect("reads the file"))
        })
    }

    fn json((code, text): (std::process::ExitCode, String)) -> (bool, Value) {
        let json = serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}: {text}"));
        (code == std::process::ExitCode::SUCCESS, json)
    }

    fn pack(root: &Path, discovery: &Discovery) -> (bool, Value) {
        json(exec_pack_with_discovery(
            root,
            None,
            PackCompression::Deflate,
            None,
            OutputFormat::Json,
            discovery,
        ))
    }

    /// The game finds the same files in a mod folder with sources, in one
    /// with ready-made files, and in the packed mod. Two players who have
    /// the mod in different forms can play together, because the simulation
    /// of each has the same digest.
    #[test]
    fn a_mod_with_sources_plays_with_its_package() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("m5-same");
        let discovery = discovery(&temp);
        let root = bench_mod(&temp, "sources");
        let sources = open(&temp, &discovery, &root, &[]);
        assert_eq!(sources.asset_failures(), []);
        let files = found(&sources);
        assert!(files.iter().all(Option::is_some));

        let ready = temp.0.join("ready");
        let bytes = files.each_ref().map(|file| file.as_deref().expect("found"));
        write_files(
            &ready,
            &[
                ("mod.toml", mod_toml("bench", Game::Kotor2).as_bytes()),
                ("override/bench.mdl", bytes[0]),
                ("override/bench.mdx", bytes[1]),
                ("override/bench_wood.tpc", bytes[2]),
            ],
        );
        let (packed, answer) = pack(&root, &discovery);
        assert!(packed, "{answer}");
        assert_eq!(answer["left_out"], serde_json::json!([MODEL, PICTURE]));
        let package = PathBuf::from(answer["output"].as_str().expect("the package"));
        let archive = std::fs::read(&package).expect("reads the package");
        let archive = vfs::kjkm::KjkmArchive::from_bytes(archive.into()).expect("a package");
        let mut names: Vec<&str> = (archive.entries().iter())
            .map(|entry| entry.path.as_str())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "mod.toml",
                "override/bench.mdl",
                "override/bench.mdx",
                "override/bench_wood.tpc"
            ]
        );
        for (form, path) in [("ready", &ready), ("package", &package)] {
            let install = open(&temp, &discovery, path, &[]);
            assert_eq!(found(&install), files, "{form}");
            let digests = |install: &Install| install.sim_profile_digest().expect("a digest");
            assert_eq!(digests(&install), digests(&sources), "{form}");
        }

        // A changed size is another model, so the digest changes too.
        let taller = BENCH.replace("size = [1.2, 0.4, 0.05]", "size = [1.2, 0.4, 0.06]");
        write_files(&root, &[(MODEL, taller.as_bytes())]);
        let changed = open(&temp, &discovery, &root, &[]);
        assert_ne!(changed.sim_profile_digest(), sources.sim_profile_digest());
        // Studio opens the mods of a running game again after a change.
        let again = sources.remount_mods().expect("opens the mods again");
        assert_eq!(found(&again), found(&changed));
        assert_ne!(found(&again)[0], files[0]);
    }

    /// A profile can hide a converted file, as it can hide any other.
    #[test]
    fn a_profile_hides_a_converted_file() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("m5-hidden");
        let discovery = discovery(&temp);
        let root = bench_mod(&temp, "sources");
        let install = open(&temp, &discovery, &root, &["override/bench_wood.tpc"]);
        assert!(found(&install)[0].is_some());
        assert_eq!(found(&install)[2], None);
    }

    /// The game starts without a file that kjk cannot convert, and the mod
    /// manager shows one warning for the mod. Checking, building and packing
    /// the mod end in an error that names the file and the line.
    #[test]
    fn a_broken_model_is_a_warning_in_play_and_an_error_for_its_maker() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("m5-warning");
        let discovery = discovery(&temp);
        let root = bench_mod(&temp, "sources");
        write_files(
            &root,
            &[
                ("models/typo.kjkmdl.toml", b"\n[[shape]]\n"),
                ("textures/cut.png", &png(8, 8, 255)[..40]),
            ],
        );
        let install = open(&temp, &discovery, &root, &[]);
        assert!(found(&install).iter().all(Option::is_some));
        let failures = install.asset_failures().iter();
        let failures = failures.map(|failed| (failed.layer.as_str(), &failed.failure));
        let shown = issues::asset_failures(failures);
        let [issue] = shown.as_slice() else {
            panic!("one warning: {shown:?}");
        };
        assert_eq!(
            (issue.code, issue.mods.as_slice()),
            ("M209", &["bench".to_string()][..])
        );
        assert_eq!(issue.title, "kjk cannot use 2 files of bench.");
        assert_eq!(issue.files, ["models/typo.kjkmdl.toml", "textures/cut.png"]);
        assert!(issues::is_warning_code(issue.code), "the mod stays on");

        let where_it_is = "models/typo.kjkmdl.toml: line 2: unknown table \"shape\"";
        let error = issue.error.as_deref().expect("says why");
        assert!(error.contains(where_it_is), "{error}");
        let check = exec_check_with_discovery(&root, OutputFormat::Json, false, &discovery);
        let build = exec_build(&root, OutputFormat::Json);
        for (command, (worked, answer)) in [
            ("check", json(check)),
            ("build", json(build)),
            ("pack", pack(&root, &discovery)),
        ] {
            assert!(!worked, "{command}: {answer}");
            let text = answer.to_string().replace("\\\"", "\"");
            assert!(text.contains(where_it_is), "{command}: {text}");
            assert!(text.contains("textures/cut.png"), "{command}: {text}");
        }
    }

    /// `kjk mod build` converts ahead of time and writes nothing into the
    /// mod. A mod without anything to build is not an error.
    #[test]
    fn building_a_mod_converts_its_models() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("m5-build");
        let discovery = discovery(&temp);
        let root = bench_mod(&temp, "sources");
        let before = listing(&root);
        let (built, answer) = json(exec_build(&root, OutputFormat::Json));
        assert!(built, "{answer}");
        assert_eq!(
            answer["converted"],
            serde_json::json!([
                "override/bench.mdl",
                "override/bench.mdx",
                "override/bench_wood.tpc"
            ])
        );
        assert_eq!(listing(&root), before);

        write_files(
            &root,
            &[("models/old.fbx", b""), ("override/bench_wood.tga", b"")],
        );
        let check = exec_check_with_discovery(&root, OutputFormat::Json, false, &discovery);
        let (checked, answer) = json(check);
        assert!(checked, "{answer}");
        let warnings = answer["warnings"].to_string();
        for words in [
            "bench/models/old.fbx: kjk reads only .glb files here",
            "bench/textures/bench_wood.png: the mod also has override/bench_wood.tga",
        ] {
            assert!(warnings.contains(words), "{warnings}");
        }

        let plain = temp.0.join("plain");
        write_files(
            &plain,
            &[("mod.toml", mod_toml("plain", Game::Kotor1).as_bytes())],
        );
        let (code, text) = exec_build(&plain, OutputFormat::Text);
        assert_eq!(code, std::process::ExitCode::SUCCESS, "{text}");
        assert!(
            text.contains("has no models, pictures or WASM modules"),
            "{text}"
        );
    }
}
