//! Tests for milestone M5 of the mod manager: the pictures of
//! `kjk mod preview`, and the folders and the second process that it uses.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use glam::{Vec3, Vec4};
use kjk::mod_making::{Found, find_mod, out_folder, trial_profile};
use kjk::mod_preview::{MOST_TURNS, PreviewWish, preview, scene_of};
use kjk::mod_scene::{self, Job, Places, Preview, Shown, camera};
use kjk::mod_templates::{self, ModTemplate, TemplateKind};
use kjk::model_numbers::Taken;
use kjk_game::profile::LoadedProfile;
use kjk_game::viewer::LoadedScene;
use kjk_game::weapons::Sabers;
use mod_manager::access::{self, Change, Mode};
use mod_manager::trials::{self, Earlier, RunFolder};
use mod_manager::{Caller, ErrorCode};
use vfs::profile::{LayerKind, Profile};
use vfs::{Discovery, Game};

use crate::mod_manager_m1::{Kjk, Temp, add, kjk, write_files};
use crate::mod_manager_m5_content::{mod_with_a_blaster, small_game, table, whole_mod, write_mod};
use crate::mod_manager_m5_models::png;
use crate::mod_manager_m5_templates::{plain, who};

/// One unit of Jedi Academy in metres.
const METRES: f32 = 0.0254;

/// Where a point is in the picture of a camera: -1 to 1 from the left to the
/// right, and from the bottom to the top. `None` is behind the camera.
fn on_picture(point: Vec3, pose: &[f32; 6], aspect: f32) -> Option<(f32, f32)> {
    let [x, y, z, yaw, pitch, fov] = *pose;
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    let ahead = Vec3::new(
        yaw.cos() * pitch.cos(),
        yaw.sin() * pitch.cos(),
        pitch.sin(),
    );
    let right = ahead.cross(Vec3::Z).normalize();
    let up = right.cross(ahead);
    let to = point - Vec3::new(x, y, z);
    let slope = (fov.to_radians() / 2.0).tan() * to.dot(ahead);
    (slope > 0.0).then(|| (to.dot(right) / (slope * aspect), to.dot(up) / slope))
}

/// The camera of a preview has every point of the thing in its picture, and
/// the thing fills the picture. That is so from every side and for things of
/// every shape. A thing that points at the camera does not touch it.
#[test]
fn the_whole_thing_is_in_the_picture() {
    // The points of a thing, and whether it fills the picture.
    let shapes: [(&[[f32; 3]], bool); 5] = [
        // A hilt that stands, one with two blades to its sides, a thing that
        // is far away from the middle, a very small one, and an arrow.
        (
            &[[0.0, 0.0, -0.12], [0.0, 0.02, 1.1], [0.03, 0.0, 0.0]],
            true,
        ),
        (
            &[
                [0.0, 0.0, -0.1],
                [0.0, 0.0, 1.0],
                [0.0, 0.2, 0.1],
                [0.0, -0.2, 0.1],
            ],
            true,
        ),
        (
            &[
                [100.0, 50.0, 700.0],
                [100.6, 50.1, 701.8],
                [100.6, 50.0, 700.0],
                [100.0, 50.1, 701.8],
            ],
            true,
        ),
        (
            &[
                [0.0, 0.0, 0.0],
                [0.002, 0.001, 0.001],
                [0.002, 0.0, 0.0],
                [0.0, 0.001, 0.001],
            ],
            true,
        ),
        (
            &[[-0.1, 0.0, 0.0], [0.1, 0.0, 0.0], [0.0, 3.0, -0.5]],
            false,
        ),
    ];
    for (shape, fills) in shapes {
        let points: Vec<Vec3> = shape.iter().copied().map(Vec3::from_array).collect();
        for from in [0.0, 25.0, 90.0, 210.0, 300.0] {
            for aspect in [800.0 / 600.0, 600.0 / 800.0] {
                let pose = camera(&points, from, -10.0, aspect);
                let [x, y, z] = pose.position;
                let fov = pose.fov.expect("an angle of view");
                let numbers = [x, y, z, pose.yaw, pose.pitch, fov];
                let places = points.iter().map(|point| {
                    let place = on_picture(*point, &numbers, aspect);
                    place.unwrap_or_else(|| panic!("{point} is behind the camera"))
                });
                let most = places.fold(0.0f32, |most, (x, y)| most.max(x.abs()).max(y.abs()));
                let what = format!("{shape:?} from {from} fills {most} of a picture of {aspect}");
                assert!(most < 0.95 && (!fills || most > 0.85), "{what}");
                let position = Vec3::from_array(pose.position);
                let near = points.iter().map(|point| point.distance(position));
                let near = near.fold(f32::MAX, f32::min);
                assert!(near > points[0].distance(points[1]) / 5.0, "{what}: {near}");
            }
        }
    }
}

/// A preview of a mod in the small made-up game, in the folder `own`.
struct Drawn {
    own: Temp,
    scene: LoadedScene,
    script: String,
    preview: Preview,
}

/// The picture of a whole lightsaber, and the one on the mod's card in the
/// launcher, show the side blades of a crossguard from their side.
#[test]
fn a_crossguard_is_shown_from_its_side() {
    let up = [0.0, 0.0, 1.0];
    for (blades, want) in [
        (vec![up], 0.0),
        (vec![up, [0.0, 0.0, -1.0]], 0.0),
        (vec![up, [0.0, 1.0, 0.0], [0.0, -1.0, 0.0]], 90.0),
        (vec![up, [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]], 0.0),
        (vec![up, [0.7, 0.7, 0.1]], 45.0),
    ] {
        let angle = mod_scene::broadside(&blades);
        assert!((angle - want).abs() < 0.01, "{blades:?} {angle}");
    }
}

fn drawn(
    game: &Temp,
    files: &BTreeMap<String, Vec<u8>>,
    name: Option<&str>,
) -> Result<Drawn, String> {
    let test = game.0.file_name().and_then(|name| name.to_str());
    let test = test.expect("the name of the test's folder");
    drawn_in(&small_game(game), test, &|dir| write_mod(dir, files), name)
}

/// A preview of the mod that `write` writes into a folder, in the games of
/// `discovery`.
fn drawn_in(
    discovery: &Discovery,
    test: &str,
    write: &dyn Fn(&Path),
    name: Option<&str>,
) -> Result<Drawn, String> {
    let own = Temp::new(&format!("{test}-pictures"));
    let kjk = kjk(&format!("{test}-kjk"));
    write(&kjk.paths().projects.join("ours"));
    let found = find(&kjk, "ours", Caller::Person).expect("finds the mod");
    let profile = trial_profile(&kjk.service, &found, false, &own.0).expect("writes a profile");
    let profile = LoadedProfile::from_file(&profile).expect("loads the profile");
    let job = Job {
        mod_dir: found.dir,
        name: name.map(str::to_string),
        turn: 2,
    };
    let (scene, script, preview) = scene_of(&job, &profile, discovery, &own.0)?;
    Ok(Drawn {
        own,
        scene,
        script,
        preview,
    })
}

fn find(kjk: &Kjk, named: impl AsRef<Path>, caller: Caller) -> mod_manager::Result<Found> {
    find_mod(&kjk.service, named.as_ref(), &who("Somebody", caller))
}

fn files_of(shown: &Shown) -> Vec<&str> {
    shown.pictures.iter().map(|on| on.file.as_str()).collect()
}

/// A preview without a name shows every item, character, placeable, model and
/// texture of the mod once. A lightsaber has lit blades, and the picture of
/// the whole lightsaber has the end of each blade in it. The answer says from
/// where each texture comes, and why a thing has no picture.
#[test]
fn a_preview_shows_every_thing_of_a_mod() {
    let game = Temp::new("preview-game");
    let drawn = drawn(&game, &whole_mod(), None).expect("makes the scene");
    let shown = &drawn.preview.shown;
    let kinds: Vec<(&str, &str)> = (shown.iter())
        .map(|shown| (shown.name.as_str(), shown.kind.as_str()))
        .collect();
    // The texture of the hilt and the pictures of the inventory are on things
    // that are here already.
    assert_eq!(
        kinds,
        [
            ("my_saber", "lightsaber"),
            ("ia_jedirobe_012", "texture"),
            ("my_icon", "texture"),
            ("pfbi12", "texture"),
            ("pmbi12", "texture"),
        ]
    );

    let saber = &shown[0];
    assert_eq!(saber.model.as_deref(), Some("w_lghtsbr_143"));
    assert_eq!(
        files_of(saber),
        [
            "my_saber-000.png",
            "my_saber-180.png",
            "my_saber-whole.png",
            "iw_lghtsbr_143.png"
        ]
    );
    let textures: Vec<(&str, &str)> = (saber.textures.iter())
        .map(|on| (on.name.as_str(), on.from.as_str()))
        .collect();
    assert_eq!(textures, [("my_metal", "mod"), ("iw_lghtsbr_143", "mod")]);
    let [blade] = saber.blades.as_slice() else {
        panic!("{:?}", saber.blades);
    };
    let length = blade.length;
    assert!((length - 1.0).abs() < 0.02, "{length}");
    // A blade that is not live is lit at its full length.
    assert_eq!(drawn.scene.blades.len(), 1);
    assert!(drawn.scene.blades.iter().all(|blade| !blade.live));

    // The script takes each picture that is not flat, from the camera that
    // stands before it, and ends the game.
    let steps: Vec<&str> = drawn.script.split("; ").collect();
    assert_eq!(steps.last(), Some(&"quit"));
    let at = Vec3::from_array(drawn.scene.models[drawn.scene.blades[0].model].offset);
    let tip = at + Vec3::from_array(blade.origin) + Vec3::from_array(blade.direction) * length;
    for (file, has_tip) in [("000", false), ("180", false), ("whole", true)] {
        let step = format!("screenshot my_saber-{file}");
        let taken = steps.iter().position(|other| *other == step);
        let taken = taken.unwrap_or_else(|| panic!("{step} in {steps:?}"));
        let last = |start: &str| -> Vec<f32> {
            let step = steps[..taken]
                .iter()
                .rev()
                .find_map(|on| on.strip_prefix(start));
            let numbers = step.expect(start).split(' ');
            numbers
                .map(|text| text.parse().expect("a number"))
                .collect()
        };
        let pose: [f32; 6] = last("camera ").try_into().expect("a camera");
        let size = last("size ");
        let (x, y) = on_picture(tip, &pose, size[0] / size[1]).expect("before the camera");
        let inside = x.abs() < 1.0 && y.abs() < 1.0;
        assert_eq!(inside, has_tip, "the end of the blade in {file}: {x} {y}");
    }

    // The made-up game has no bodies and no placeables.
    let notes = &drawn.preview.notes;
    for (name, why) in [
        ("my_robe", "The game cannot draw this character"),
        ("my_friend", "The game cannot draw this character"),
        ("my_chest", "The game cannot read this placeable."),
    ] {
        let start = format!("{name}: {why}");
        assert!(
            notes.iter().any(|note| note.starts_with(&start)),
            "{start} in {notes:?}"
        );
    }
    // A flat picture is there before the game starts.
    for flat in ["iw_lghtsbr_143.png", "my_icon.png"] {
        assert!(drawn.own.0.join(flat).is_file(), "{flat}");
    }
}

/// A preview with a name shows one thing: an item, a model or a texture, of
/// the mod or of the game, with or without the ending of its file. A texture
/// is on the model that has it.
#[test]
fn a_preview_shows_the_thing_with_a_name() {
    let game = Temp::new("preview-names");
    type Case<'a> = (&'a str, Option<(&'a str, Option<&'a str>)>);
    let hilt = Some("w_lghtsbr_143");
    let cases: [Case; 9] = [
        ("my_saber", Some(("lightsaber", hilt))),
        ("MY_SABER.UTI", Some(("lightsaber", hilt))),
        ("w_lghtsbr_143", Some(("model", hilt))),
        ("w_lghtsbr_143.glb", Some(("model", hilt))),
        ("my_metal.png", Some(("texture", hilt))),
        ("my_icon", Some(("texture", None))),
        // The game's own picture.
        ("iw_lngswrd_143", Some(("texture", None))),
        ("my_saber.utc", None),
        ("nothing", None),
    ];
    for (name, want) in cases {
        let found = drawn(&game, &whole_mod(), Some(name));
        let Some((kind, model)) = want else {
            let why = found.err().expect("no such thing");
            assert!(
                why.contains(&format!("with the name {name}.")),
                "{name}: {why}"
            );
            continue;
        };
        let found = found.unwrap_or_else(|why| panic!("{name}: {why}"));
        let [shown] = found.preview.shown.as_slice() else {
            panic!("{name}: {:?}", found.preview.shown);
        };
        assert_eq!(
            (shown.kind.as_str(), shown.model.as_deref()),
            (kind, model),
            "{name}"
        );
        assert!(!shown.pictures.is_empty(), "{name}");
    }
}

/// A preview says where a model starts and ends, where the hand holds it, and
/// where a blaster's shots start. The numbers are in metres and in the space
/// of the model.
#[test]
fn a_preview_says_where_the_hand_and_the_barrel_are() {
    let game = Temp::new("preview-places");
    // The hilt of a double-bladed lightsaber that reaches further down than
    // up. The blades start at its ends.
    let mut double = mod_with_a_blaster();
    let hilt = double.remove("models/w_lghtsbr_143.kjkmdl.toml");
    let hilt = String::from_utf8(hilt.expect("the hilt")).expect("a text");
    let hilt = hilt.replace("from = [0.0, 0.0, -0.12]", "from = [0.0, 0.0, -0.2]");
    let below = "\n[[blades]]\nstart = [0.0, 0.0, -0.19]\ndirection = [0.0, 0.0, -1.0]\nlength = 1.0\ntexture = \"w_lsabrered01\"\n";
    let model = "w_dblsbr_143";
    double.insert(
        format!("models/{model}.kjkmdl.toml"),
        (hilt + below).into_bytes(),
    );
    type Point = [f32; 3];
    type Case<'a> = (&'a str, [Point; 2], Option<Point>, Option<Point>);
    let origin = Some([0.0; 3]);
    let grip = [[-0.018, -0.018, -0.12], [0.018, 0.018, 0.12]];
    let cases: [Case; 4] = [
        (
            "my_blaster",
            [[-0.015, -0.1, 0.055], [0.015, 0.3, 0.105]],
            origin,
            Some([0.0, 0.32, 0.08]),
        ),
        (
            model,
            [[-0.018, -0.018, -0.2], [0.018, 0.018, 0.12]],
            Some([0.0, 0.0, -0.04]),
            None,
        ),
        ("my_saber", grip, origin, None),
        ("my_icon", grip, None, None),
    ];
    for (name, [from, to], hand, muzzle) in cases {
        let files = if name == model {
            &double
        } else {
            &mod_with_a_blaster()
        };
        let drawn = drawn(&game, files, Some(name)).expect("makes the scene");
        let Some(places) = &drawn.preview.shown[0].places else {
            assert!(hand.is_none(), "{name} has no places");
            continue;
        };
        let near = |found: Point, wanted: Point| {
            Vec3::from_array(found).distance(Vec3::from_array(wanted)) < 0.005
        };
        let same = |found: Option<Point>, wanted: Option<Point>| match (found, wanted) {
            (Some(found), Some(wanted)) => near(found, wanted),
            (found, wanted) => found == wanted,
        };
        assert!(
            near(places.from, from)
                && near(places.to, to)
                && same(places.hand, hand)
                && same(places.muzzle, muzzle),
            "{name}: {places:?}"
        );
    }
}

/// The numbers in a cell of a table in a lesson, such as `-0.07 to 0.30`.
fn numbers(cell: &str) -> Vec<f32> {
    cell.split(|c: char| !(c.is_ascii_digit() || c == '-' || c == '.'))
        .filter_map(|word| word.parse().ok())
        .collect()
}

/// Every weapon that `kjk mod new` makes is as large as the game's own of its
/// kind, and the hand holds both at the same place. The sizes in the lesson
/// are the sizes of the game's models. The models are read from the games on
/// this computer.
#[test]
fn a_new_weapon_is_as_large_as_the_games_own() {
    let here = kjk_game::discover();
    let weapons = || {
        ModTemplate::every()
            .into_iter()
            .filter_map(|(template, kind)| Some((template, kind?)))
            .filter(|(_, kind)| *kind != TemplateKind::Merchant)
    };
    for game in [Game::Kotor1, Game::Kotor2] {
        if here.get(game).is_none() {
            continue;
        }
        for (template, kind) in weapons() {
            let what = format!("{} in {}", kind.as_str(), game.key());
            let write = |dir: &Path| {
                let new = plain(dir, (template, Some(kind)), game);
                mod_templates::make(&new, &|_, _| Taken::default()).expect(&what);
            };
            let temp = Temp::new("weapon-lesson");
            write(&temp.0.join("ours"));
            let lesson = temp.0.join("ours").join(mod_templates::LESSON_FILE);
            let lesson = fs::read_to_string(lesson).expect("the lesson");
            let models = temp.0.join("ours/models");
            let model = fs::read_dir(models)
                .expect("the models")
                .next()
                .expect("a model");
            let model = model
                .expect("a model")
                .file_name()
                .into_string()
                .expect("a name");
            let class = model.rsplit_once('_').expect("a number").0;
            let names = format!("{model},{class}_001").replace(".kjkmdl.toml", "");
            let drawn = drawn_in(&here, "weapon-sizes", &write, Some(&names)).expect(&what);
            let places = drawn
                .preview
                .shown
                .iter()
                .map(|shown| shown.places.as_ref());
            let [Some(own), Some(theirs)] = places.collect::<Vec<_>>()[..] else {
                panic!("{what}: {:?}", drawn.preview.shown);
            };
            // How far each end of the model is from the hand.
            let ends = |places: &Places| {
                let [_, y, z] = places.hand.expect("a hand");
                let ([_, back, low], [_, front, high]) = (places.from, places.to);
                Vec4::new(back - y, front - y, low - z, high - z)
            };
            let apart = (ends(own) - ends(theirs)).abs().max_element();
            assert!(apart < 0.06, "{what}: {own:?} and {theirs:?}");
            assert_eq!(own.muzzle.is_some(), kind == TemplateKind::Pistol, "{what}");
            if let Some((own, theirs)) = own.muzzle.zip(theirs.muzzle) {
                let apart = Vec3::from_array(own).distance(Vec3::from_array(theirs));
                assert!(apart < 0.01, "{what}: {own:?} and {theirs:?}");
            }

            // The row of the kind in the lesson. A cell has one number for a
            // size, or the smallest and the largest.
            let start = match kind {
                TemplateKind::Sword | TemplateKind::Merchant => continue,
                TemplateKind::Pistol => "| Blaster pistol |",
                TemplateKind::Single => "| Single |",
                TemplateKind::Short => "| Short |",
                TemplateKind::Double => "| Double-bladed |",
            };
            let row = lesson.lines().find(|line| line.starts_with(start));
            let cells: Vec<Vec<f32>> = row.expect(&what).split('|').map(numbers).collect();
            let [back, front, low, high] = ends(theirs).to_array();
            let sizes: Vec<(&[f32], f32)> = if kind == TemplateKind::Pistol {
                let muzzle = theirs.muzzle.expect("a muzzle");
                let ends = cells[4].iter().chain(&cells[5]).chain(&cells[6]);
                let sizes = [back, front, low, high].into_iter().chain(muzzle);
                ends.map(std::slice::from_ref).zip(sizes).collect()
            } else {
                let (below, above) = cells[3].split_at(cells[3].len() / 2);
                vec![(&cells[2], high - low), (below, -low), (above, high)]
            };
            assert!(sizes.len() >= 3, "{what}: {cells:?}");
            for (cell, size) in sizes {
                let [Some(least), Some(most)] = [cell.first(), cell.last()] else {
                    panic!("{what}: {cells:?}");
                };
                let right = (least - 0.011..most + 0.011).contains(&size);
                assert!(right, "{what}: the lesson says {cell:?} for {size}");
            }
        }
    }
}

/// A preview of a large mod shows eight things and names the others.
#[test]
fn a_preview_of_a_large_mod_names_what_it_leaves_out() {
    let game = Temp::new("preview-many");
    let mut files = whole_mod();
    files.retain(|rel, _| rel == "mod.toml");
    for n in 0..10 {
        files.insert(format!("textures/wall_{n}.png"), png(8, 8, 255));
    }
    let drawn = drawn(&game, &files, None).expect("makes the scene");
    assert_eq!(drawn.preview.shown.len(), 8);
    let [note] = drawn.preview.notes.as_slice() else {
        panic!("{:?}", drawn.preview.notes);
    };
    assert!(note.ends_with("wall_8, wall_9."), "{note}");
}

/// A texture of clothes is on a body. The body is one that a player can
/// choose, or else one with a head, because the table of the game also has
/// bodies without a head.
#[test]
fn a_texture_of_clothes_is_on_a_whole_character() {
    let game = Temp::new("preview-body");
    let shape = |texture: &str| {
        let sizes = "center = [0.0, 0.0, 0.9]\nsize = [0.4, 0.3, 1.8]";
        format!("[[shapes]]\nname = \"all\"\nkind = \"box\"\n{sizes}\ntexture = {texture:?}\n")
    };
    let looks = table(
        [
            "label",
            "modeltype",
            "modela",
            "modeli",
            "texi",
            "normalhead",
        ],
        &[
            ["Bare", "B", "my_body", "my_body", "PMBI", "****"],
            ["Somebody", "B", "my_body", "my_body", "PMBI", "0"],
            ["Player", "B", "my_body", "my_body", "PMBI", "1"],
        ],
    );
    let heads = table(["head"], &[["head_0"], ["head_1"]]);
    let mut files = whole_mod();
    files.extend(
        [
            ("override/appearance.2da", looks),
            ("override/heads.2da", heads),
            // The head is where the body has this mesh.
            (
                "models/my_body.kjkmdl.toml",
                shape("my_metal").replace("all", "headhook").into_bytes(),
            ),
            ("models/head_0.kjkmdl.toml", shape("my_icon").into_bytes()),
            (
                "models/head_1.kjkmdl.toml",
                shape("w_lsabrered01").into_bytes(),
            ),
        ]
        .map(|(rel, bytes)| (rel.to_string(), bytes)),
    );
    for (player, face) in [("0", "my_icon"), ("1", "w_lsabrered01")] {
        let portraits = table(["forpc", "appearancenumber"], &[[player, "2"]]);
        files.insert("override/portraits.2da".into(), portraits);
        let drawn = drawn(&game, &files, Some("pmbi12")).expect("makes the scene");
        let shown = &drawn.preview.shown[0];
        let textures: Vec<&str> = shown.textures.iter().map(|on| on.name.as_str()).collect();
        assert_eq!(shown.kind, "texture");
        assert!(
            textures.contains(&"pmbi12") && textures.contains(&face),
            "{player}: {textures:?}"
        );
    }
    // A preview shows the looks of characters by their rows, and several
    // things at once.
    let looks = drawn(&game, &files, Some("look:1, LOOK:2,my_icon")).expect("makes the scene");
    let shown: Vec<(&str, &str, bool)> = (looks.preview.shown.iter())
        .map(|shown| {
            let has_face = shown.textures.iter().any(|on| on.name == "w_lsabrered01");
            (shown.name.as_str(), shown.kind.as_str(), has_face)
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("look:1", "look", false),
            ("look:2", "look", true),
            ("my_icon", "texture", false)
        ]
    );
    for name in ["look:3", "look:one", "my_icon,nothing"] {
        let refused = drawn(&game, &files, Some(name))
            .err()
            .expect("no such thing");
        let missing = name.rsplit(',').next().expect("a name");
        assert!(
            refused.contains(&format!("with the name {missing}.")),
            "{refused}"
        );
    }
}

const DAY: u64 = 24 * 60 * 60 * 1_000_000;

/// kjk keeps the newest run of each mod, and the runs of the last seven days
/// while all runs together have at most 1 GB.
#[test]
fn the_pictures_of_a_week_stay() {
    const MB: u64 = 1 << 20;
    let now = 100 * DAY;
    // The runs, each with the mod's name, its age in hours and its size in MB,
    // and whether kjk keeps it.
    type Case<'a> = &'a [(&'a str, u64, u64, bool)];
    let cases: [Case; 5] = [
        &[("a", 0, 1, true), ("a", 5, 1, true), ("a", 167, 1, true)],
        &[("a", 0, 1, true), ("a", 169, 1, false)],
        // The newest run of a mod stays, whatever its age and size are.
        &[
            ("a", 0, 1, true),
            ("b", 900, 2000, true),
            ("b", 901, 1, false),
        ],
        // The oldest runs go first when there is no room for all.
        &[
            ("a", 0, 400, true),
            ("a", 1, 400, true),
            ("b", 2, 200, true),
            ("a", 3, 100, false),
            ("a", 4, 1, false),
        ],
        &[("a", 0, 1024, true), ("a", 1, 1, false), ("b", 30, 0, true)],
    ];
    for case in cases {
        let run = |(n, (id, hours, size, _)): (usize, &(&str, u64, u64, bool))| Earlier {
            path: n.to_string().into(),
            id: id.to_string(),
            began: now - hours * DAY / 24,
            bytes: size * MB,
        };
        let kept = trials::kept(case.iter().enumerate().map(run).collect(), now);
        for (n, (.., want)) in case.iter().enumerate() {
            let is_kept = kept.iter().any(|run| run.path == Path::new(&n.to_string()));
            assert_eq!(is_kept, *want, "run {n} of {case:?}");
        }
    }
}

/// Every run has a folder of its own. A new run removes the folders of old
/// ones. It leaves the folder of a run that is still going, and the folder of
/// the test games.
#[test]
fn old_pictures_go_away_by_themselves() {
    let kjk = kjk("trials");
    let trials = kjk.paths().trials();
    let settings = trials::home(kjk.paths()).join("settings.json");
    let old = |days: u64, id: &str| {
        let folder = trials.join(format!(
            "{}-{id}",
            mod_manager::fsio::now_micros() - days * DAY
        ));
        write_files(&folder, &[("a.png", b"a picture")]);
        folder
    };
    write_files(&trials::home(kjk.paths()), &[("settings.json", b"{}")]);
    let [going, ended, yesterday] = [old(30, "ours"), old(20, "ours"), old(1, "ours")];
    let only = old(40, "other");
    let mark = trials::in_use(&going).expect("marks the folder");

    let made: Vec<RunFolder> = std::thread::scope(|scope| {
        let start = |_| scope.spawn(|| trials::new_folder(kjk.paths(), "ours"));
        let started: Vec<_> = (0..16).map(start).collect();
        let made = started.into_iter().map(|run| run.join().expect("a run"));
        made.collect::<mod_manager::Result<_>>().expect("folders")
    });
    let folders: BTreeSet<&Path> = made.iter().map(|folder| &**folder).collect();
    assert_eq!(folders.len(), made.len());
    assert!(folders.iter().all(|folder| folder.is_dir()));
    let there = || [&going, &ended, &yesterday, &only, &settings].map(|path| path.exists());
    assert_eq!(there(), [true, false, true, true, true]);

    drop(mark);
    trials::new_folder(kjk.paths(), "ours").expect("a folder");
    assert_eq!(there(), [false, false, true, true, true]);
}

/// The mod's `mod.toml` with `more` at its end.
fn manifest(id: &str, more: &str) -> Vec<u8> {
    let head = "version = \"1.0.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n";
    format!("[mod]\nid = {id:?}\nname = {id:?}\n{head}{more}").into_bytes()
}

/// A mod's name means the one in My mods, or else the one in the library. A
/// person may name any folder, and an AI only one that it may read. An AI may
/// look at mods when its access is off, but it may write pictures only to My
/// mods and Downloads, and only when it may change mods.
#[test]
fn a_preview_follows_the_limits_of_the_player() {
    let kjk = kjk("preview-limits");
    let mods = [
        (kjk.temp.0.join("downloads/both"), "both"),
        (kjk.temp.0.join("downloads/stored"), "stored"),
        (kjk.temp.0.join("elsewhere"), "elsewhere"),
    ];
    for (dir, id) in &mods {
        write_files(dir, &[("mod.toml", &manifest(id, ""))]);
    }
    kjk.run(vec![add(&mods[0].0), add(&mods[1].0)]);
    let own = kjk.paths().projects.join("both");
    write_files(&own, &[("mod.toml", &manifest("both", ""))]);
    let mode = |mode| {
        access::change(kjk.paths(), Change::Mode(mode), Caller::Person).expect("changes the mode");
    };

    mode(Mode::Off);
    for caller in [Caller::Person, Caller::Ai] {
        let both = find(&kjk, "both", caller).expect("the mod in My mods");
        assert_eq!(both.dir, own);
        let stored = find(&kjk, "stored", caller).expect("the mod in the library");
        assert!(
            stored.dir.starts_with(kjk.paths().mods()),
            "{:?}",
            stored.dir
        );
        let missing = find(&kjk, "missing", caller).err().expect("no such mod");
        assert_eq!(missing.code, ErrorCode::ModNotFound);
    }
    find(&kjk, &mods[2].0, Caller::Person).expect("a person names any folder");
    let refused = find(&kjk, &mods[2].0, Caller::Ai).err().expect("elsewhere");
    assert_eq!(refused.code, ErrorCode::PathDenied);

    let out = |to: &Path, caller| {
        let made = out_folder(&kjk.service, to, &who("Claude", caller));
        made.map(|folder| folder.path().is_dir())
            .map_err(|error| error.code)
    };
    let (outside, inside) = (kjk.temp.0.join("pictures"), own.join("pictures"));
    assert_eq!(out(&inside, Caller::Ai), Err(ErrorCode::AccessDisabled));
    assert!(!inside.exists());
    mode(Mode::Allow);
    assert_eq!(out(&inside, Caller::Ai), Ok(true));
    for denied in [&outside, &kjk.paths().mods().join("pictures")] {
        assert_eq!(out(denied, Caller::Ai), Err(ErrorCode::PathDenied));
        assert!(!denied.exists());
    }
    assert_eq!(out(&outside, Caller::Person), Ok(true));

    for turn in [0, MOST_TURNS + 1] {
        let wish = PreviewWish {
            dir: "both".into(),
            turn,
            ..PreviewWish::default()
        };
        let person = who("You", Caller::Person);
        let refused = preview(&kjk.service, &wish, &person, &mut || {}).expect_err("the turn");
        assert!(refused.message.contains("--turn"), "{}", refused.message);
    }
}

/// A test game has the game and the mod alone, or the mods of the active
/// profile and the mod once. A mod that needs others does not run alone.
#[test]
fn a_test_game_has_the_right_mods() {
    let kjk = kjk("trial-profile");
    kjk.add("alpha");
    let own = kjk.paths().projects.join("ours");
    write_files(&own, &[("mod.toml", &manifest("ours", ""))]);
    let needy = kjk.paths().projects.join("needy");
    let needs = manifest("needy", "\n[requires]\nmods = [\"alpha\"]\n");
    write_files(&needy, &[("mod.toml", &needs)]);
    // The profile has the mod already, before alpha.
    kjk.run(vec![add("ours")]);

    let mods = |id: &str, in_profile| {
        let found = find(&kjk, id, Caller::Person).expect("finds the mod");
        let folder = trials::new_folder(kjk.paths(), id).expect("makes a folder");
        let file = trial_profile(&kjk.service, &found, in_profile, &folder)?;
        let text = fs::read_to_string(&file).expect("reads the profile");
        let profile = Profile::from_toml(&text).expect("a profile");
        let mods: Vec<(String, PathBuf)> = (profile.layers.iter())
            .filter(|layer| layer.kind == LayerKind::ModFolder || layer.name == "alpha")
            .map(|layer| (layer.name.clone(), layer.path.clone().expect("a folder")))
            .collect();
        let player =
            |kind| (profile.layers.iter()).any(|layer| layer.kind == kind && layer.enabled);
        // The player's own Override folder is there only with the profile.
        assert_eq!(player(LayerKind::Override), in_profile, "{text}");
        for (_, path) in &mods {
            assert!(path.is_absolute() && path.is_dir(), "{}", path.display());
        }
        mod_manager::Result::Ok(mods.into_iter().map(|(name, _)| name).collect::<Vec<_>>())
    };
    assert_eq!(mods("ours", false).expect("runs alone"), ["ours"]);
    assert_eq!(mods("ours", true).expect("runs"), ["alpha", "ours"]);
    // The mod that it needs comes from the profile, also when it is off there.
    assert_eq!(mods("needy", false).expect("runs"), ["alpha", "needy"]);
    let lost = kjk.paths().projects.join("lost");
    let needs = manifest("lost", "\n[requires]\nmods = [\"nowhere\"]\n");
    write_files(&lost, &[("mod.toml", &needs)]);
    let refused = mods("lost", false).expect_err("needs a mod that is not there");
    assert!(refused.message.contains("does not have it"), "{refused:?}");
    assert_eq!(refused.quoted.as_deref(), Some("nowhere"));
    assert_eq!(
        mods("needy", true).expect("runs"),
        ["alpha", "ours", "needy"]
    );
}

/// The second process has its own kjk folder and no sound. kjk says how it
/// ended, also when it ends with an error or does not end at all. Only a game
/// that a person plays has no time limit, and it has sound.
#[cfg(unix)]
#[test]
fn a_second_process_that_hangs_is_stopped() {
    use kjk::child_run::{ChildRun, Open};
    let temp = Temp::new("child-run");
    let home = temp.0.join("home");
    let limited = |script: &str, limit| {
        let run = ChildRun {
            args: vec!["-c".into(), script.into()],
            folder: &temp.0,
            home: &home,
            settings: temp.0.join("own.json"),
            limit,
        };
        let mut waited = 0;
        let ended = run.wait_for(Path::new("/bin/sh"), &mut || waited += 1);
        (ended.expect("starts the program"), waited)
    };
    let run = |script: &str| limited(script, Some(Duration::from_secs(1)));
    let says = "echo \"mute $KJK_MUTE, limit $KJK_RUN_LIMIT\"; echo $KJK_SETTINGS";
    let settings = temp.0.join("own.json").display().to_string();
    for (limit, sound) in [(Some(5), "mute 1, limit 5"), (None, "mute , limit ")] {
        let (ended, _) = limited(says, limit.map(Duration::from_secs));
        assert_eq!(ended.log, format!("{sound}\n{settings}\n"));
    }
    let (ended, _) = run("echo \"run folder: $KJK_HOME/pictures\"; echo $KJK_SAVES >&2");
    assert_eq!(ended.failure, None);
    assert_eq!(ended.run_folder, Some(home.join("pictures")));
    let saves = home.join("saves").display().to_string();
    assert!(ended.log.contains(&saves), "{}", ended.log);

    let (ended, _) = run("echo no; exit 3");
    let failure = ended.failure.expect("an error");
    assert!(failure.contains("ended with an error"), "{failure}");

    let started = std::time::Instant::now();
    let (ended, waited) = run("echo before; exec sleep 60");
    let failure = ended.failure.expect("an error");
    assert!(failure.contains("did not end after 1 seconds"), "{failure}");
    assert_eq!(ended.log, "before\n");
    assert!(waited > 3 && started.elapsed() < Duration::from_secs(30));

    // A game that a person plays goes on, but it has to begin in time.
    let opened = |script: &str| {
        let plan = temp.0.join("plan.json");
        let _ = fs::remove_file(&plan);
        let run = ChildRun {
            args: vec!["-c".into(), script.into()],
            folder: &temp.0,
            home: &home,
            settings: temp.0.join("own.json"),
            limit: None,
        };
        let open = Open {
            ready: &|| plan.is_file(),
            within: Duration::from_secs(2),
            more: Duration::from_millis(300),
        };
        run.leave_open_for(Path::new("/bin/sh"), &mut || {}, &open)
            .expect("starts the program")
    };
    let started = std::time::Instant::now();
    let hangs = opened("exec sleep 60").expect("kjk stops the game");
    let failure = hangs.failure.expect("an error");
    assert!(
        failure.contains("did not begin after 2 seconds"),
        "{failure}"
    );
    assert!(started.elapsed() < Duration::from_secs(30));
    assert!(opened("echo {} > plan.json; exec sleep 5").is_none());
    let closed = opened("echo {} > plan.json").expect("the game closed");
    assert_eq!(closed.failure, None);
}

/// A game without Jedi Academy has numbers of its own for the blades, and a
/// preview uses them too. The blades reach as far from the hand as with Jedi
/// Academy, within 5 millimetres. That is true when this computer has Jedi
/// Academy.
#[test]
fn blades_are_as_long_without_jedi_academy() {
    let discovery = kjk_game::discover();
    let Ok(stack) = kjk_game::viewer_ja::stack(&discovery) else {
        return;
    };
    let ja = Sabers::load(&kjk_game::viewer_ja::Files::base(&stack)).expect("the sabers");
    let own = Sabers::stand_in();
    // How far the blades of a double-bladed lightsaber reach, and how long
    // the blade of the others is.
    let reaches = |sabers: &Sabers| -> Vec<f32> {
        let staff = sabers.staff.ends.iter().zip(&sabers.staff.lengths);
        let staff = staff.map(|((start, _), length)| start[2].abs() + length * METRES);
        let single = sabers.single.lengths.iter().map(|length| length * METRES);
        single.chain(staff).collect()
    };
    let (own, ja) = (reaches(&own), reaches(&ja));
    assert_eq!((own.len(), ja.len()), (3, 3));
    for (own, ja) in own.iter().zip(&ja) {
        assert!((own - ja).abs() < 0.005, "{own} and {ja}");
    }
}
