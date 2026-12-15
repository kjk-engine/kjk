//! The file writers, Jedi Academy levels, console and sound tests that came
//! over from PR #767 in milestone M1 of the kjk Studio port
//! (`docs/pr767-port/briefs/M1.md`), and the tests of the review findings
//! fixed on top of them. `docs/TESTS.md` lists each one.
//!
//! No test needs a game install. Two tests also read the installs when
//! there are any. `room_models_moved_and_turned` and `room_models_renamed`
//! check a room model they build in memory, and then up to four rooms with
//! animations of each KOTOR install. `edit_needs_an_edit_reader` reads the
//! mods' tables of the KOTOR installs, as `kjk play` does when it checks a
//! script line that it refuses. `strref_or_written_cell` makes a small
//! install of its own in the temporary folder.
//!
//! Five tests use the console, the game or the launcher, which build Bevy.
//! They run only with `--features rig`: `console_edit_quoted_words`,
//! `tool_window_is_not_a_player_run`, `missing_level_message`,
//! `command_line_asks` and `edit_needs_an_edit_reader`.

/// A model as kjk writes one for a room it builds (`fmt_odyssey::mdl::written`,
/// proposed 2026-11-27, awaiting approval), on meshes the test makes. A
/// model of two meshes reads back with both, each with its texture and its
/// corners. The mesh that names a lightmap reads back as lightmapped, and
/// the mesh that names none does not: it used to be marked as lightmapped
/// too. A mesh whose texture's name is not ASCII is refused, and so are
/// 65,535 meshes, one more than a model can number.
///
/// The model's lightmap takes a new name of 16 characters, and one of 17 is
/// refused, as a resource's name is. The model is moved and turned. With
/// its root claiming 5,000 nodes under it, more than the 4,096 a model is
/// moved with, it is refused by both: the nodes past 4,096 used to be left
/// where they were without a word. No installs.
#[test]
fn room_model_written() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::mdl::{Model, WrittenMesh, relit, shifted, turned, written};
    let mesh = |name: &str, texture: &str, lightmap: &str| WrittenMesh {
        name: name.to_string(),
        texture: texture.to_string(),
        lightmap: lightmap.to_string(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        uv2: vec![[0.25, 0.25], [0.75, 0.25], [0.25, 0.75]],
        triangles: vec![[0, 1, 2]],
        material: 4,
        transparency_hint: 0,
    };
    let (mdl, mdx) = written(
        "room",
        &[
            mesh("room_0", "wall", "jl0123456789abcd"),
            mesh("room_1", "floor", ""),
        ],
    )
    .unwrap();
    let model = Model::parse(&mdl, &mdx).unwrap();
    let read: Vec<(String, String, bool, usize)> = (model.root.children.iter())
        .filter_map(|node| {
            let mesh = node.mesh.as_ref()?;
            Some((
                node.name.clone(),
                mesh.textures[0].clone(),
                mesh.lightmapped,
                mesh.positions.len(),
            ))
        })
        .collect();
    assert_eq!(
        read,
        [
            ("room_0".to_string(), "wall".to_string(), true, 3),
            ("room_1".to_string(), "floor".to_string(), false, 3),
        ]
    );
    let refused =
        |meshes: &[WrittenMesh]| written("room", meshes).err().map(|error| error.to_string());
    assert!(
        refused(&[mesh("room_0", "w\u{e4}nde", "")]).is_some_and(|why| why.contains("not ASCII")),
        "a texture's name that is not ASCII"
    );
    assert!(
        refused(&vec![WrittenMesh::default(); 65_535])
            .is_some_and(|why| why.contains("more than a model can number")),
        "65,535 meshes"
    );
    let named = |new: &str| relit(&mdl, &|_| Some(new.to_string())).map(|(_, names)| names);
    assert_eq!(
        named("lm0123456789abcd").ok(),
        Some(vec!["jl0123456789abcd".to_string()]),
        "a lightmap renamed to 16 characters"
    );
    assert!(named("lm0123456789abcde").is_err(), "17 characters");
    assert!(shifted(&mdl, [1.0, 2.0, 3.0]).is_ok() && turned(&mdl, (1.0, 0.0)).is_ok());
    // The root's count of the nodes under it, after the 12 bytes of the
    // file's header: the root's place is at 40, and its count at 48 of it.
    let root = u32::from_le_bytes(mdl[52..56].try_into().unwrap()) as usize;
    let mut damaged = mdl.clone();
    damaged[12 + root + 48..12 + root + 52].copy_from_slice(&5000u32.to_le_bytes());
    for moved in [
        shifted(&damaged, [1.0, 2.0, 3.0]),
        turned(&damaged, (1.0, 0.0)),
    ] {
        let why = moved.err().map(|error| error.to_string());
        assert!(
            why.as_ref()
                .is_some_and(|why| why.contains("5000 nodes under a root")),
            "{why:?}"
        );
    }
    eprintln!("a model of 2 meshes reads back, one of them lightmapped");
}
/// A room cut from a Jedi Academy level (`asset_ja::level_rooms`, proposed
/// 2026-11-26, awaiting approval), on a shape the test makes. The cut is a
/// wedge 10 metres long and 1 metre wide at its far end, 2 metres high,
/// with a margin of 0.1 metres. Its two long faces meet at 5.7 degrees, so
/// moved out by the margin they meet 2 metres beyond the wedge's tip, not
/// 0.1. A point 1 metre beyond the tip is in the room, and a triangle
/// there is cut into the room too: the two used to disagree, and the
/// triangle was left to the rest of the level. 2.5 metres beyond the tip,
/// both give the rest of the level. A square room's margin is as it was:
/// 0.05 metres outside a wall is in the room and 0.2 metres is not. No
/// installs.
#[test]
fn ja_room_cut_sharp_corner() {
    approved_tests::init_stage_plugins();
    use asset_ja::level_rooms::{Cut, REST, RoomCuts, Shape};
    let room = |points: &[[f32; 3]]| {
        RoomCuts {
            names: vec![REST.to_string(), "room".to_string()],
            cuts: vec![Cut {
                room: 1,
                shape: Shape {
                    points: points.to_vec(),
                    up: 2.0,
                    down: 0.0,
                    margin: 0.1,
                },
            }],
        }
        .cutter()
    };
    // A small triangle at `at`, level, and the rooms its pieces are in.
    let rooms_of = |cutter: &asset_ja::level_rooms::Cutter, at: [f32; 3]| -> Vec<usize> {
        let [x, y, z] = at;
        let triangle = [[x, y, z], [x + 0.1, y, z], [x, y + 0.03, z]];
        let mut rooms: Vec<usize> = (cutter.pieces(triangle).iter())
            .map(|(room, _)| *room)
            .collect();
        rooms.sort_unstable();
        rooms.dedup();
        rooms
    };

    let wedge = room(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 1.0, 0.0]]);
    let beyond = [-1.0, -0.05, 1.0];
    assert_eq!(
        wedge.room_at(beyond),
        1,
        "1 m beyond the tip is in the room"
    );
    assert_eq!(rooms_of(&wedge, beyond), [1], "and so is a triangle there");
    let far = [-2.5, -0.05, 1.0];
    assert_eq!(wedge.room_at(far), 0, "2.5 m beyond the tip is not");
    assert_eq!(rooms_of(&wedge, far), [0]);
    // Inside the wedge itself, as before.
    assert_eq!(wedge.room_at([9.0, 0.4, 1.0]), 1);
    assert_eq!(rooms_of(&wedge, [9.0, 0.4, 1.0]), [1]);

    let square = room(&[
        [0.0, 0.0, 0.0],
        [4.0, 0.0, 0.0],
        [4.0, 4.0, 0.0],
        [0.0, 4.0, 0.0],
    ]);
    assert_eq!(square.room_at([4.05, 2.0, 1.0]), 1);
    assert_eq!(rooms_of(&square, [3.98, 2.0, 1.0]), [1]);
    assert_eq!(square.room_at([4.2, 2.0, 1.0]), 0);
    assert_eq!(rooms_of(&square, [4.2, 2.0, 1.0]), [0]);
    eprintln!("a wedge's sharp corner and a square room cut triangles as they hold points");
}

/// An entity of a Jedi Academy level with the key and value pairs `pairs`.
fn ja_entity(pairs: &[(&str, &str)]) -> fmt_ja::bsp::Entity {
    fmt_ja::bsp::Entity(
        (pairs.iter())
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect(),
    )
}

/// A model of a Jedi Academy level with the box from `min` to `max`, and
/// its spans of the level's surfaces and brushes, each as its first and its
/// count.
fn ja_model(
    min: [f32; 3],
    max: [f32; 3],
    surfaces: (u32, u32),
    brushes: (u32, u32),
) -> fmt_ja::bsp::Model {
    fmt_ja::bsp::Model {
        min,
        max,
        surfaces,
        brushes,
    }
}

/// The doors of a Jedi Academy level (`asset_ja::movers`, proposed
/// 2026-11-26, awaiting approval), on a level the test makes. A door whose
/// model is built round an origin stands at the origin, where the level
/// draws it: its foot is the middle of its model moved by the origin. It
/// used to stand where its model lies, near the level's zero point. A door
/// without an origin stands where its model lies, as before. Two parts of
/// one team are one door, named by the first name either part has, and
/// open from the start when either part is. No installs.
#[test]
fn ja_door_origin_and_team() {
    approved_tests::init_stage_plugins();
    use fmt_ja::bsp::Bsp;
    let model = |min: [f32; 3], max: [f32; 3]| ja_model(min, max, (0, 0), (0, 0));
    let bsp = Bsp {
        models: vec![
            model([-4096.0; 3], [4096.0; 3]),
            // Built round its origin, 16 wide, 64 across and 96 high.
            model([-8.0, -32.0, 0.0], [8.0, 32.0, 96.0]),
            // At its own place.
            model([100.0, -32.0, 0.0], [116.0, 32.0, 96.0]),
            // The two halves of a gate.
            model([300.0, 0.0, 0.0], [316.0, 64.0, 96.0]),
            model([300.0, 64.0, 0.0], [316.0, 128.0, 96.0]),
        ],
        entities: vec![
            ja_entity(&[("classname", "worldspawn")]),
            ja_entity(&[
                ("classname", "func_door"),
                ("model", "*1"),
                ("origin", "500 200 16"),
            ]),
            ja_entity(&[("classname", "func_door"), ("model", "*2")]),
            ja_entity(&[
                ("classname", "func_door"),
                ("model", "*3"),
                ("team", "gate"),
            ]),
            ja_entity(&[
                ("classname", "func_door"),
                ("model", "*4"),
                ("team", "gate"),
                ("targetname", "the_gate"),
                ("spawnflags", "1"),
            ]),
        ],
        ..Bsp::default()
    };
    let movers = asset_ja::movers::movers(&bsp);
    let doors = asset_ja::movers::doors(&movers);
    assert_eq!(doors.len(), 3, "{doors:?}");
    assert_eq!(
        doors[0].foot(),
        [500.0, 200.0, 16.0],
        "a door round an origin"
    );
    assert_eq!(
        (doors[0].min, doors[0].max),
        ([492.0, 168.0, 16.0], [508.0, 232.0, 112.0])
    );
    assert_eq!(
        doors[1].foot(),
        [108.0, 0.0, 0.0],
        "a door at its own place"
    );
    let gate = doors[2];
    assert_eq!(gate.parts.len(), 2);
    assert_eq!(gate.name, "the_gate");
    assert!(gate.starts_open);
    assert_eq!(gate.foot(), [308.0, 64.0, 0.0]);
    eprintln!("3 doors: one round its origin, one at its place, one team of two");
}

/// What a Jedi Academy level's reader refuses or bounds (`fmt_ja::bsp`,
/// proposed 2026-11-26, awaiting approval), on tables the test makes. The
/// visibility table of three clusters answers for a pair inside it by the
/// pair's bit. For a cluster it has no row or no bit for, it answers that
/// nothing is seen: the cluster 8 used to be read from the next cluster's
/// row and came out as seen. A level with no table sees everything.
///
/// A light grid's cells are counted by the nearest whole number. With cells
/// 33.3 wide in a world from -1340 to 1040, the grid has 72 cells along
/// that axis. Worked out, the 71 steps between its first and last point
/// come to 70.99999, and cut off that gave 71 cells.
///
/// A level whose brush, or whose brush's side, names a shader it lacks is
/// refused, as one whose surface does. A level of one brush with its
/// shader passes. No installs.
#[test]
fn ja_level_bounds() {
    approved_tests::init_stage_plugins();
    use fmt_ja::bsp::{Brush, BrushSide, Bsp, Plane, Shader, Visibility, grid_layout};
    let level = |brush_shader: u32, side_shader: u32| Bsp {
        shaders: vec![Shader {
            name: "textures/probe/wall".into(),
            surface_flags: 0,
            content_flags: 0,
        }],
        planes: vec![Plane {
            normal: [0.0, 0.0, 1.0],
            dist: 0.0,
        }],
        brushes: vec![Brush {
            sides: (0, 1),
            shader: brush_shader,
        }],
        brush_sides: vec![BrushSide {
            plane: 0,
            shader: side_shader,
        }],
        ..Bsp::default()
    };
    assert_eq!(level(0, 0).checked(), Ok(()));
    let refused = |level: Bsp| level.checked().err().map(|error| error.to_string());
    assert!(
        refused(level(1, 0)).is_some_and(|why| why.contains("brush 0 names shader 1")),
        "a brush's shader"
    );
    assert!(
        refused(level(0, 7)).is_some_and(|why| why.contains("a brush side names a shader")),
        "a brush side's shader"
    );
    let (_, cells) = grid_layout(
        [33.3, 64.0, 128.0],
        [-1340.0, 0.0, 0.0],
        [1040.0, 640.0, 1280.0],
    );
    assert_eq!(
        cells,
        [72, 11, 11],
        "the light grid's cells along each axis"
    );
    // Cluster 0 sees itself, cluster 1 sees all three, cluster 2 itself.
    let table = Visibility {
        clusters: 3,
        row_bytes: 1,
        rows: vec![0b001, 0b111, 0b100],
    };
    assert!(table.sees(0, 0) && table.sees(1, 2) && table.sees(2, 2));
    assert!(!table.sees(0, 1) && !table.sees(2, 0));
    assert!(
        !table.sees(0, 8),
        "a cluster past the row's end is not seen"
    );
    assert!(!table.sees(0, 3) && !table.sees(3, 0) && !table.sees(usize::MAX, 0));
    assert!(
        Visibility::default().sees(7, 9),
        "no table: everything is seen"
    );
    eprintln!("a visibility table of 3 clusters answers inside its rows alone");
}
/// A `--cmds` script's `edit` command keeps a part in double quotes as one
/// word, spaces and all, and a `;` inside quotes does not end the
/// command. A reply "Who are you?" used to come out as three replies.
/// The script is parsed for a run that reads edit requests
/// (`console::parse_with_edits`). The parser's crate builds Bevy, so the
/// test needs `--features rig`.
#[cfg(feature = "rig")]
#[test]
fn console_edit_quoted_words() {
    approved_tests::init_stage_plugins();
    let parse = console::parse_with_edits;
    let script = r#"wait 2f; edit conversation tst replies line 2 "Who are you?" "Leave; now." ""; screenshot"#;
    let commands = parse(script).unwrap();
    assert_eq!(commands.len(), 3, "{commands:?}");
    let words = [
        "conversation",
        "tst",
        "replies",
        "line",
        "2",
        "Who are you?",
        "Leave; now.",
        "",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(commands[1], console::Command::Edit(words));
    // Shown as written, with the quotes back.
    assert_eq!(
        commands[1].to_string(),
        r#"edit conversation tst replies line 2 "Who are you?" "Leave; now." """#
    );
    // A command with no quotes reads as before.
    let plain = parse("edit select creature 0").unwrap();
    assert_eq!(
        plain[0],
        console::Command::Edit(["select", "creature", "0"].map(String::from).to_vec())
    );
    // A quote that is opened and never closed is an error that names its
    // command. The rest of the script used to become part of that command.
    let open =
        parse("wait 2f; edit conversation tst replies line 2 \"Who are you?; screenshot\nquit")
            .unwrap_err();
    assert_eq!(open.index, 2, "{open}");
    assert_eq!(
        open.text,
        "edit conversation tst replies line 2 \"Who are you?; screenshot"
    );
    assert!(open.reason.contains("double quote"), "{open}");
}
/// A sound object's template as the level editor plays it for its user
/// (`asset_odyssey::sound::Emitter`): its flags, its pause and its sounds
/// are read from the UTS, and its mixing group follows from whether it
/// loops and whether it is positional.
#[test]
fn sound_object_template_for_the_editor() {
    approved_tests::init_stage_plugins();
    use asset_odyssey::sound::{Emitter, Group};
    use fmt_odyssey::gff::{GffField, GffStruct, GffValue};

    let field = |label: &str, value: GffValue| GffField {
        label: label.as_bytes().to_vec(),
        value,
    };
    let sound = |name: &str| GffStruct {
        id: 0,
        fields: vec![field("Sound", GffValue::ResRef(name.as_bytes().to_vec()))],
    };
    let uts = GffStruct {
        id: u32::MAX,
        fields: vec![
            field("Active", GffValue::Byte(1)),
            field("Continuous", GffValue::Byte(1)),
            field("Looping", GffValue::Byte(0)),
            field("Positional", GffValue::Byte(0)),
            field("Interval", GffValue::Dword(20000)),
            field("IntervalVrtn", GffValue::Dword(5000)),
            field("Volume", GffValue::Byte(52)),
            field(
                "Sounds",
                GffValue::List(vec![sound("as_pl_tarwal2_01"), sound("as_pl_tarwal2_02")]),
            ),
        ],
    };
    let emitter = Emitter::read(&uts);
    assert!(emitter.active && emitter.continuous && !emitter.looping);
    assert_eq!(emitter.interval_ms, 20000);
    assert_eq!(emitter.volume, 52);
    assert_eq!(emitter.sounds, ["as_pl_tarwal2_01", "as_pl_tarwal2_02"]);
    assert_eq!(emitter.group(), Group::GlobalShot);
    let looping = Emitter {
        looping: true,
        positional: true,
        ..emitter
    };
    assert_eq!(looping.group(), Group::PositionalAmbient);
}

/// A tool's window is not a player's run (`kjk_game::crash::PlayerRun`,
/// finding 8 of the PR #767 review, proposed 2026-12-10, awaiting
/// approval). A run with a window and no script is a player's run, and only
/// a player's run backs saves up and tells of a crash at the next start. A
/// window opened by a tool, such as kjk Studio, also has a window and no
/// script. The tool marks it with `RunOptions::tool_window`, which kjk
/// Studio starts to set in milestone M4 of its port. Such a window used to
/// count as a player's run, so closing it the hard way would have shown a
/// crash notice at the next start of the game. A headless run and a run
/// with a script are not players' runs, as before. The game is built only
/// with `--features rig`.
#[cfg(feature = "rig")]
#[test]
fn tool_window_is_not_a_player_run() {
    approved_tests::init_stage_plugins();
    use kjk_game::crash::PlayerRun;
    // (headless, script, tool window, a player's run)
    for (headless, script, tool_window, player) in [
        (false, "", false, true),
        (false, "", true, false),
        (true, "", false, false),
        (false, "wait 2f", false, false),
        (false, "  ", true, false),
    ] {
        assert_eq!(
            PlayerRun::of(headless, script, tool_window),
            PlayerRun(player),
            "headless {headless}, script {script:?}, tool window {tool_window}"
        );
    }
}

/// A model as one mesh node under its root, with the mesh's lightmap named
/// `lightmap`, as `fmt_odyssey::mdl::written` writes it.
fn one_mesh_model(lightmap: &str) -> Vec<u8> {
    use fmt_odyssey::mdl::{WrittenMesh, written};
    let mesh = WrittenMesh {
        name: "room_0".to_string(),
        texture: "wall".to_string(),
        lightmap: lightmap.to_string(),
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        uv1: vec![[0.0, 0.0]; 3],
        uv2: vec![[0.0, 0.0]; 3],
        triangles: vec![[0, 1, 2]],
        ..WrittenMesh::default()
    };
    written("room", &[mesh]).unwrap().0
}

/// The word at offset `at` of a model file, after its file header.
fn model_word(mdl: &[u8], at: usize) -> usize {
    u32::from_le_bytes(mdl[12 + at..16 + at].try_into().unwrap()) as usize
}

/// Puts `word` at offset `at` of a model file, after its file header.
fn put_model_word(mdl: &mut [u8], at: usize, word: u32) {
    mdl[12 + at..16 + at].copy_from_slice(&word.to_le_bytes());
}

/// What `relit`, `shifted` and `turned` read of a model
/// (`fmt_odyssey::mdl`, finding 80 of the PR #767 review, proposed
/// 2026-12-10, awaiting approval), on a model of one mesh that the test
/// makes. No installs.
///
/// The games read the controllers and the children of a node only when its
/// flag word is a node type they know, as `Model::parse` does. A mesh node
/// whose flag word has an unknown bit, and which claims a million
/// controllers, is now left as it is. `relit` finds no lightmap in it, and
/// `shifted` and `turned` move the model. They used to read the node's
/// controllers and refuse the model.
///
/// `relit` refuses a node that claims 5,000 children, more than the 4,096
/// that `shifted` and `turned` take. It used to read each of them. It also
/// refuses a file of 100 bytes, too short for a model's headers.
#[test]
fn room_model_copies_bounded() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::mdl::{relit, shifted, turned};
    let mdl = one_mesh_model("lm_room");
    let names = |mdl: &[u8]| {
        relit(mdl, &|_| None)
            .map(|(_, names)| names)
            .map_err(|error| error.to_string())
    };
    assert_eq!(names(&mdl), Ok(vec!["lm_room".to_string()]));
    let root = model_word(&mdl, 40);
    let mesh = model_word(&mdl, model_word(&mdl, root + 44));

    let mut odd = mdl.clone();
    let flags = u16::from_le_bytes([odd[12 + mesh], odd[13 + mesh]]) | 0x8000;
    odd[12 + mesh..14 + mesh].copy_from_slice(&flags.to_le_bytes());
    put_model_word(&mut odd, mesh + 60, 1_000_000);
    assert_eq!(names(&odd), Ok(Vec::new()), "a node of an unknown type");
    assert!(shifted(&odd, [1.0, 2.0, 3.0]).is_ok() && turned(&odd, (1.0, 0.0)).is_ok());

    let mut many = mdl.clone();
    put_model_word(&mut many, root + 48, 5000);
    let why = names(&many).unwrap_err();
    assert!(why.contains("5000 nodes under a node"), "{why}");
    assert!(names(&mdl[..100]).is_err(), "a file of 100 bytes");
}

/// A room model's name, its MDL and its MDX.
type RoomFiles = (String, Vec<u8>, Vec<u8>);

/// Up to `most` room models of `game`'s install that have animations, as
/// (name, MDL, MDX), from the layouts in the install's own layers. None
/// without the install.
fn animated_rooms(game: vfs::Game, most: usize) -> Option<Vec<RoomFiles>> {
    use fmt_odyssey::ResType;
    let discovery = approved_tests::discovery();
    let install = discovery.get(game)?;
    let index = vfs::DirIndex::of_install(install).expect("the install indexes");
    let base = vfs::resolver::Resolver::base(game, &index, vfs::resolver::TextureQuality::High)
        .expect("the install opens");
    let read = |name: &str, restype| {
        base.find(name, restype)
            .and_then(|found| found.location.read().ok())
    };
    let mut layouts: Vec<String> = (base.every_layer(&index).iter())
        .flat_map(|layer| {
            (layer.resources.keys())
                .filter(|(_, restype)| *restype == ResType::LYT)
                .map(|(name, _)| name.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    layouts.sort();
    layouts.dedup();
    let mut rooms: Vec<RoomFiles> = Vec::new();
    for layout in layouts {
        let Some(layout) = read(&layout, ResType::LYT)
            .and_then(|bytes| fmt_odyssey::lyt::Layout::parse(&bytes).ok())
        else {
            continue;
        };
        for room in layout.rooms {
            let name = room.model.to_ascii_lowercase();
            if rooms.iter().any(|(known, _, _)| *known == name) {
                continue;
            }
            let (Some(mdl), Some(mdx)) = (read(&name, ResType::MDL), read(&name, ResType::MDX))
            else {
                continue;
            };
            let animated = fmt_odyssey::mdl::Model::parse(&mdl, &mdx)
                .is_ok_and(|model| !model.animations.is_empty());
            if animated {
                rooms.push((name, mdl, mdx));
                if rooms.len() == most {
                    return Some(rooms);
                }
            }
        }
    }
    Some(rooms)
}

/// A node of a model that `built_model` writes: the number of its name, its
/// place, its controllers and the nodes under it.
struct BuiltNode {
    name: u16,
    position: [f32; 3],
    keys: Vec<BuiltKey>,
    children: Vec<BuiltNode>,
}

/// A controller of a `BuiltNode`: its kind, its columns, whether its rows
/// are Bézier curves, and its values, row after row.
struct BuiltKey {
    kind: u32,
    columns: u8,
    bezier: bool,
    values: Vec<f32>,
}

/// A KOTOR 1 model file of the node tree `root`, whose nodes are named by
/// their numbers in `names`, and of the animations `animations`, each as
/// (its name, the name of its root, its node tree). Its nodes have no mesh,
/// so it needs no MDX. It is laid out as `fmt_odyssey::mdl::Model::parse`
/// reads one.
fn built_model(
    names: &[&str],
    root: &BuiltNode,
    animations: &[(&str, &str, BuiltNode)],
) -> Vec<u8> {
    fn put(data: &mut [u8], at: usize, bytes: &[u8]) {
        data[at..at + bytes.len()].copy_from_slice(bytes);
    }
    fn word(data: &mut [u8], at: usize, word: u32) {
        put(data, at, &word.to_le_bytes());
    }
    // An array's place, its count and its count again.
    fn array(data: &mut [u8], at: usize, offset: usize, count: usize) {
        for (field, value) in [(0, offset), (4, count), (8, count)] {
            word(data, at + field, value as u32);
        }
    }
    // The node's children first, then its header, the list of its
    // children, its controllers and its controllers' data: each one's
    // times, then its values.
    fn node(data: &mut Vec<u8>, built: &BuiltNode) -> u32 {
        let children: Vec<u32> = (built.children.iter())
            .map(|child| node(data, child))
            .collect();
        let at = data.len();
        data.resize(at + 80, 0);
        put(data, at, &fmt_odyssey::mdl::FLAG_HEADER.to_le_bytes());
        put(data, at + 2, &built.name.to_le_bytes());
        put(data, at + 4, &built.name.to_le_bytes());
        for (axis, value) in built.position.iter().enumerate() {
            word(data, at + 16 + axis * 4, value.to_bits());
        }
        word(data, at + 28, 1f32.to_bits());
        let list = data.len();
        for child in &children {
            data.extend_from_slice(&child.to_le_bytes());
        }
        let keys = data.len();
        data.resize(keys + built.keys.len() * 16, 0);
        let mut floats: Vec<f32> = Vec::new();
        for (k, key) in built.keys.iter().enumerate() {
            let per_row = usize::from(key.columns) * if key.bezier { 3 } else { 1 };
            let rows = key.values.len() / per_row;
            let at = keys + k * 16;
            word(data, at, key.kind);
            put(data, at + 6, &(rows as u16).to_le_bytes());
            put(data, at + 8, &(floats.len() as u16).to_le_bytes());
            floats.extend((0..rows).map(|row| row as f32));
            put(data, at + 10, &(floats.len() as u16).to_le_bytes());
            floats.extend(&key.values);
            data[at + 12] = key.columns | if key.bezier { 16 } else { 0 };
        }
        let values = data.len();
        for value in &floats {
            data.extend_from_slice(&value.to_bits().to_le_bytes());
        }
        array(data, at + 44, list, children.len());
        array(data, at + 56, keys, built.keys.len());
        array(data, at + 68, values, floats.len());
        at as u32
    }

    // The geometry header (80 bytes) and the model header (116).
    let mut data = vec![0u8; 80 + 116];
    let table = data.len();
    data.resize(table + names.len() * 4, 0);
    for (i, name) in names.iter().enumerate() {
        let at = data.len();
        data.extend_from_slice(name.as_bytes());
        data.push(0);
        word(&mut data, table + i * 4, at as u32);
    }
    let root_at = node(&mut data, root);
    let mut headers = Vec::new();
    for (name, root_name, tree) in animations {
        let top = node(&mut data, tree);
        let at = data.len();
        data.resize(at + 136, 0);
        put(&mut data, at + 8, name.as_bytes());
        word(&mut data, at + 40, top);
        word(&mut data, at + 80, 1f32.to_bits());
        put(&mut data, at + 88, root_name.as_bytes());
        headers.push(at as u32);
    }
    let list = data.len();
    for header in &headers {
        data.extend_from_slice(&header.to_le_bytes());
    }
    word(&mut data, 0, 4_273_776);
    put(&mut data, 8, names[0].as_bytes());
    word(&mut data, 40, root_at);
    word(&mut data, 44, names.len() as u32);
    data[76] = 2;
    array(&mut data, 80 + 8, list, headers.len());
    for (axis, value) in [-4.0f32, -4.0, 0.0, 4.0, 4.0, 3.0].iter().enumerate() {
        word(&mut data, 80 + 24 + axis * 4, value.to_bits());
    }
    word(&mut data, 80 + 52, 1f32.to_bits());
    put(&mut data, 80 + 56, b"null");
    array(&mut data, 80 + 104, table, names.len());

    let mut file = Vec::new();
    for word in [0, data.len() as u32, 0] {
        file.extend_from_slice(&word.to_le_bytes());
    }
    file.extend_from_slice(&data);
    file
}

/// A room model with three animations, built in memory as
/// (name, MDL, MDX), for the tests of `shifted`, `turned` and `renamed`.
/// The room `room` has two nodes under its root, `rooma` and `room_lamp`.
/// Under `rooma` is `room_fan`, and under that `room_blade`.
///
/// - `open` is rooted at the model. Its `rooma` moves and turns, its
///   orientation as a Bézier curve of two rows, and its `room_fan` turns.
/// - `spin` is rooted at `room_fan`, a node below the root's children. Its
///   `room_blade` moves and turns.
/// - `wave` is rooted at `rooma`, the room's `a` node, which it moves.
fn animated_room_model() -> RoomFiles {
    use fmt_odyssey::mdl::{CONTROLLER_ORIENTATION, CONTROLLER_POSITION};
    let key = |kind: u32, bezier: bool, values: &[f32]| BuiltKey {
        kind,
        columns: if kind == CONTROLLER_POSITION { 3 } else { 4 },
        bezier,
        values: values.to_vec(),
    };
    let node =
        |name: u16, position: [f32; 3], keys: Vec<BuiltKey>, children: Vec<BuiltNode>| BuiltNode {
            name,
            position,
            keys,
            children,
        };
    let tilted = [0.0, 0.6, 0.0, 0.8];
    // Two rows of a Bézier curve, each its value and two control points.
    let curve = [
        [0.0, 0.0, 0.0, 1.0],
        [0.0, 0.6, 0.0, 0.8],
        [0.6, 0.0, 0.0, 0.8],
        [0.0, 0.0, 0.6, 0.8],
        [0.8, 0.0, 0.0, 0.6],
        [0.0, 0.8, 0.0, 0.6],
    ]
    .concat();
    let room = node(
        0,
        [0.0; 3],
        Vec::new(),
        vec![
            node(
                1,
                [1.0, 2.0, 0.0],
                vec![
                    key(CONTROLLER_POSITION, false, &[1.0, 2.0, 0.0]),
                    key(CONTROLLER_ORIENTATION, false, &tilted),
                ],
                vec![node(
                    3,
                    [0.5, 0.0, 1.0],
                    Vec::new(),
                    vec![node(4, [0.0, 0.25, 0.0], Vec::new(), Vec::new())],
                )],
            ),
            node(2, [3.0, 0.0, 2.0], Vec::new(), Vec::new()),
        ],
    );
    let open = node(
        0,
        [0.0; 3],
        Vec::new(),
        vec![
            node(
                1,
                [1.0, 2.0, 0.0],
                vec![
                    key(CONTROLLER_POSITION, false, &[1.0, 2.0, 0.0, 1.5, 2.5, 0.0]),
                    key(CONTROLLER_ORIENTATION, true, &curve),
                ],
                vec![node(
                    3,
                    [0.5, 0.0, 1.0],
                    vec![key(CONTROLLER_ORIENTATION, false, &tilted)],
                    Vec::new(),
                )],
            ),
            node(2, [3.0, 0.0, 2.0], Vec::new(), Vec::new()),
        ],
    );
    let spin = node(
        3,
        [0.5, 0.0, 1.0],
        Vec::new(),
        vec![node(
            4,
            [0.0, 0.25, 0.0],
            vec![
                key(CONTROLLER_POSITION, false, &[0.0, 0.25, 0.0]),
                key(CONTROLLER_ORIENTATION, false, &tilted),
            ],
            Vec::new(),
        )],
    );
    let wave = node(
        1,
        [1.0, 2.0, 0.0],
        vec![key(
            CONTROLLER_POSITION,
            false,
            &[1.0, 2.0, 0.0, 1.0, 2.5, 0.5],
        )],
        Vec::new(),
    );
    let mdl = built_model(
        &["room", "rooma", "room_lamp", "room_fan", "room_blade"],
        &room,
        &[
            ("open", "room", open),
            ("spin", "room_fan", spin),
            ("wave", "rooma", wave),
        ],
    );
    ("room".to_string(), mdl, Vec::new())
}

/// Each node of `before` beside the same node of `after`, which has the
/// same tree, and whether it is one of the nodes named `names` with none of
/// them above it.
fn node_pairs<'a>(
    (before, after): (&'a fmt_odyssey::mdl::Node, &'a fmt_odyssey::mdl::Node),
    names: &std::collections::HashSet<String>,
    inside: bool,
    out: &mut Vec<(&'a fmt_odyssey::mdl::Node, &'a fmt_odyssey::mdl::Node, bool)>,
) {
    let named = !inside && names.contains(&before.name.to_ascii_lowercase());
    out.push((before, after, named));
    for pair in before.children.iter().zip(&after.children) {
        node_pairs(pair, names, inside || named, out);
    }
}

/// Checks the room model `mdl` named `name` moved and turned, as
/// `room_models_moved_and_turned` describes. Gives whether `shifted` moved
/// it: it refuses a model with a node whose position is a Bézier curve.
fn moved_and_turned(name: &str, mdl: &[u8], mdx: &[u8]) -> bool {
    use fmt_odyssey::mdl::{
        CONTROLLER_ORIENTATION, CONTROLLER_POSITION, Model, Node, shifted, turned,
        unpack_quaternion,
    };
    let near = |a: f32, b: f32| (a - b).abs() <= 1e-3 * a.abs().max(1.0);
    let bits = |values: &[f32]| {
        values
            .iter()
            .map(|value| value.to_bits())
            .collect::<Vec<_>>()
    };
    // A quarter of a turn about Z: (x, y) to (-y, x), and a quaternion
    // (x, y, z, w) turned by the half angle's sine and cosine.
    let turn = |[x, y]: [f32; 2]| [-y, x];
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let spin = |q: [f32; 4]| {
        [
            half * (q[0] - q[1]),
            half * (q[1] + q[0]),
            half * (q[2] + q[3]),
            half * (q[3] - q[2]),
        ]
    };
    // The same turn, up to the quaternion's sign.
    let same_turn = |a: [f32; 4], b: [f32; 4]| {
        let tolerance = |a: f32, b: f32| (a - b).abs() <= 0.01;
        (0..4).all(|i| tolerance(a[i], b[i])) || (0..4).all(|i| tolerance(a[i], -b[i]))
    };
    // Whether node `after` is node `before` turned, its place and its
    // controllers.
    let turned_node = |before: &Node, after: &Node| {
        let [x, y] = turn([before.position[0], before.position[1]]);
        assert!(
            near(after.position[0], x) && near(after.position[1], y),
            "{name}: {}",
            before.name
        );
        for (old, new) in before.controllers.iter().zip(&after.controllers) {
            match (old.kind, old.columns) {
                (CONTROLLER_POSITION, 3) => {
                    for (old, new) in old.values.chunks(3).zip(new.values.chunks(3)) {
                        let [x, y] = turn([old[0], old[1]]);
                        let turned = near(new[0], x) && near(new[1], y);
                        assert!(turned, "{name}: {}", before.name);
                    }
                }
                (CONTROLLER_ORIENTATION, 4) => {
                    for (old, new) in old.values.chunks(4).zip(new.values.chunks(4)) {
                        let wanted = spin([old[0], old[1], old[2], old[3]]);
                        assert!(
                            same_turn([new[0], new[1], new[2], new[3]], wanted),
                            "{name}: {}",
                            before.name
                        );
                    }
                }
                (CONTROLLER_ORIENTATION, 2) => {
                    for (old, new) in old.values.iter().zip(&new.values) {
                        let wanted = spin(unpack_quaternion(old.to_bits()));
                        assert!(
                            same_turn(unpack_quaternion(new.to_bits()), wanted),
                            "{name}: {}",
                            before.name
                        );
                    }
                }
                _ => assert_eq!(
                    bits(&old.values),
                    bits(&new.values),
                    "{name}: {}",
                    before.name
                ),
            }
        }
    };
    let unchanged = |before: &Node, after: &Node| {
        assert_eq!(
            bits(&before.position),
            bits(&after.position),
            "{name}: {}",
            before.name
        );
        for (old, new) in before.controllers.iter().zip(&after.controllers) {
            assert_eq!(
                bits(&old.values),
                bits(&new.values),
                "{name}: {}",
                before.name
            );
        }
    };
    // Each animation's nodes of `before` beside those of `after`, and
    // whether each is the node of one of the root's children.
    fn animated<'a>(before: &'a Model, after: &'a Model) -> Vec<(&'a Node, &'a Node, bool)> {
        let names: std::collections::HashSet<String> = (before.root.children.iter())
            .map(|child| child.name.to_ascii_lowercase())
            .collect();
        let mut pairs = Vec::new();
        for (old, new) in before.animations.iter().zip(&after.animations) {
            node_pairs((&old.root, &new.root), &names, false, &mut pairs);
        }
        pairs
    }

    let before = Model::parse(mdl, mdx).unwrap();
    let after = Model::parse(&turned(mdl, (1.0, 0.0)).unwrap(), mdx).unwrap();
    for (old, new) in before.root.children.iter().zip(&after.root.children) {
        turned_node(old, new);
    }
    for (old, new, named) in animated(&before, &after) {
        if named {
            turned_node(old, new);
        } else {
            unchanged(old, new);
        }
    }

    match shifted(mdl, [1.0, 2.0, 3.0]) {
        Ok(moved) => {
            let after = Model::parse(&moved, mdx).unwrap();
            for (old, new) in before.root.children.iter().zip(&after.root.children) {
                for axis in 0..3 {
                    let by = (axis + 1) as f32;
                    assert!(near(new.position[axis], old.position[axis] + by), "{name}");
                }
            }
            for (old, new, _) in animated(&before, &after) {
                unchanged(old, new);
            }
            true
        }
        Err(error) => {
            assert!(error.to_string().contains("Bézier"), "{name}: {error}");
            false
        }
    }
}

/// Room models with animations moved and turned
/// (`fmt_odyssey::mdl::shifted` and `turned`, finding 37 of the PR #767
/// review, proposed 2026-12-10, awaiting approval). The test checks a room
/// model it builds in memory (`animated_room_model`), so it runs without
/// any install. It then checks up to four rooms with animations of each
/// KOTOR install, and skips a game that is not installed.
///
/// An animation's position keys are offsets from a node's place at rest. A
/// model moved by 1, 2 and 3 metres has each child of its root moved by that
/// much, in its header and in its position controller. Its animations are
/// left as they were. They used to be moved too, so an animated node of a
/// moved room was moved twice while it played.
///
/// A model turned a quarter of a turn has each child of its root turned,
/// its place and its orientation. In each animation, the nodes of the same
/// names are turned too: their position keys turn as offsets do, and their
/// orientation keys turn. A Bézier orientation row is three quaternions,
/// and all three are turned. Only the first two quaternions of the built
/// model's two Bézier rows used to be turned. Every other node of an
/// animation is left as it was. That covers the nodes under such a node,
/// and every node of an animation whose root is a node further down the
/// model. The built model's `spin` is such an animation, and its node
/// `room_blade` used to be turned.
#[test]
fn room_models_moved_and_turned() {
    approved_tests::init_stage_plugins();
    let (name, mdl, mdx) = animated_room_model();
    assert!(moved_and_turned(&name, &mdl, &mdx), "the built room moves");
    let mut checked = 0;
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let Some(rooms) = animated_rooms(game, 4) else {
            println!("{}: no install, skipped", game.key());
            continue;
        };
        assert!(!rooms.is_empty(), "{}: no room with animations", game.key());
        for (name, mdl, mdx) in rooms {
            moved_and_turned(&name, &mdl, &mdx);
            println!("{}: {name} moved and turned", game.key());
            checked += 1;
        }
    }
    println!("the built room and {checked} installed rooms with animations moved and turned");
}

/// Checks the room model `mdl` named `name` copied under another name, as
/// `room_models_renamed` describes. Gives how many of its meshes are a
/// room's objects.
fn renamed_room(name: &str, mdl: &[u8], mdx: &[u8]) -> usize {
    use asset_odyssey::model::ModelIr;
    use fmt_odyssey::mdl::{Model, renamed};
    let objects = |model: &ModelIr| -> Vec<bool> {
        (model.meshes.iter())
            .map(|mesh| model.in_room_object(mesh))
            .collect()
    };
    let parsed = Model::parse(mdl, mdx).unwrap();
    let before = ModelIr::from_model(&parsed);
    let copy = Model::parse(&renamed(mdl, "kjk_copy").unwrap(), mdx).unwrap();
    assert_eq!(
        (copy.name.as_str(), copy.root.name.as_str()),
        ("kjk_copy", "kjk_copy"),
        "{name}"
    );
    let after = ModelIr::from_model(&copy);
    assert_eq!(objects(&after), objects(&before), "{name}");
    // Each animation's root, renamed as its node is.
    let old = parsed.name.to_ascii_lowercase();
    let nodes: std::collections::HashSet<String> = (copy.nodes().iter())
        .map(|node| node.name.to_ascii_lowercase())
        .collect();
    for (was, now) in parsed.animations.iter().zip(&copy.animations) {
        let root = was.root_name.to_ascii_lowercase();
        let wanted = if root == old {
            "kjk_copy".to_string()
        } else if root == format!("{old}a") {
            "kjk_copya".to_string()
        } else {
            root
        };
        let root = now.root_name.to_ascii_lowercase();
        assert_eq!(root, wanted, "{name}: animation {}", was.name);
        assert!(
            nodes.contains(&root),
            "{name}: animation {} is rooted at {root:?}, which is no node of the copy",
            was.name
        );
    }
    objects(&before).iter().filter(|&&object| object).count()
}

/// Room models copied under another name (`fmt_odyssey::mdl::renamed`,
/// finding 38 of the PR #767 review, proposed 2026-12-10, awaiting
/// approval). The test checks the room model of
/// `room_models_moved_and_turned`, built in memory, so it runs without any
/// install. It then checks up to four rooms with animations of each KOTOR
/// install, and skips a game that is not installed.
///
/// The copy named `kjk_copy` has that name, and so does its root node.
/// Every mesh that lay under the room's `a` node, the node a room's objects
/// lie under, still lies under the copy's. Only the model's name used to
/// change, so none of the copy's meshes counted as a room's objects.
///
/// An animation rooted at the model is rooted at `kjk_copy`, and one rooted
/// at the room's `a` node is rooted at `kjk_copya`. Every other animation
/// keeps its root. Each animation's root is a node of the copy. An
/// animation rooted at the `a` node used to keep the node's old name, which
/// the copy no longer had.
#[test]
fn room_models_renamed() {
    approved_tests::init_stage_plugins();
    let (name, mdl, mdx) = animated_room_model();
    renamed_room(&name, &mdl, &mdx);
    for game in [vfs::Game::Kotor1, vfs::Game::Kotor2] {
        let Some(rooms) = animated_rooms(game, 4) else {
            println!("{}: no install, skipped", game.key());
            continue;
        };
        for (name, mdl, mdx) in rooms {
            let count = renamed_room(&name, &mdl, &mdx);
            println!(
                "{}: {name} renamed, {count} meshes of its objects",
                game.key()
            );
        }
    }
}

/// Two details of a model that kjk writes for a room it builds
/// (`fmt_odyssey::mdl::written`, finding 87 of the PR #767 review,
/// proposed 2026-12-10, awaiting approval), on models of one mesh that the
/// test makes. No installs.
///
/// A mesh whose lightmap is named `NULL`, the games' word for none, is not
/// lightmapped. It used to be marked as lightmapped, as a mesh with a
/// lightmap is. Each node's header points at the model's header, at offset
/// 0. It used to point at offset 80, the end of the geometry header.
#[test]
fn room_model_written_details() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::mdl::Model;
    let lightmapped = |lightmap: &str| {
        let mdl = one_mesh_model(lightmap);
        let model = Model::parse(&mdl, &[0; 120]).unwrap();
        model.root.children[0].mesh.as_ref().unwrap().lightmapped
    };
    assert_eq!(
        ["lm_room", "", "NULL", "null"].map(lightmapped),
        [true, false, false, false]
    );
    let mdl = one_mesh_model("lm_room");
    let root = model_word(&mdl, 40);
    let mesh = model_word(&mdl, model_word(&mdl, root + 44));
    assert_eq!(
        [model_word(&mdl, root + 8), model_word(&mdl, mesh + 8)],
        [0, 0]
    );
}

/// The AABB tree of a turned walkmesh (`fmt_odyssey::bwm::Walkmesh::turned`,
/// finding 39 of the PR #767 review, proposed 2026-12-10, awaiting
/// approval), on trees the test makes over one face. No installs.
///
/// A chain of 100 boxes with the face's box at its end is made whole: the
/// top box is the turned face's box. The boxes more than 64 down the chain
/// used to keep their old places, and so did every box above them. A tree
/// whose boxes are each other's children, a loop of a damaged file, is made
/// too, and the walk ends.
#[test]
fn turned_walkmesh_boxes() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::bwm::{AabbEntry, WalkFace, Walkmesh};
    let walkmesh = |aabb: Vec<AabbEntry>| Walkmesh {
        area: true,
        use_positions: [[0.0; 3]; 4],
        position: [0.0; 3],
        vertices: vec![[1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [1.0, 3.0, 0.0]],
        faces: vec![WalkFace {
            vertices: [0, 1, 2],
            material: 4,
            normal: [0.0, 0.0, 1.0],
            distance: 0.0,
        }],
        aabb,
        adjacency: vec![[-1; 3]],
        edges: Vec::new(),
        perimeters: Vec::new(),
        aabb_word: 0,
    };
    let entry = |face: i32, children: [u32; 2]| AabbEntry {
        bounds: [0.0; 6],
        face,
        word: 0,
        plane: 0,
        children,
    };
    // A quarter of a turn round the zero point: (x, y) to (-y, x).
    let turned = |aabb| walkmesh(aabb).turned([0.0; 3], [0.0; 3], (1.0, 0.0));
    let face_box = [-3.0, 1.0, 0.0, 0.0, 2.0, 0.0];
    let near = |a: [f32; 6], b: [f32; 6]| (0..6).all(|i| (a[i] - b[i]).abs() < 1e-5);

    // Box i's children are box i + 1 twice, and box 100 is the face's.
    let mut chain: Vec<AabbEntry> = (0..100u32).map(|i| entry(-1, [i + 1, i + 1])).collect();
    chain.push(entry(0, [u32::MAX; 2]));
    let made = turned(chain);
    assert!(
        near(made.aabb[0].bounds, face_box),
        "{:?}",
        made.aabb[0].bounds
    );
    assert!(made.aabb.iter().all(|entry| near(entry.bounds, face_box)));

    // Boxes 0 and 1 are each other's children, and 1 also holds box 2,
    // the face's.
    let looped = turned(vec![
        entry(-1, [1, 1]),
        entry(-1, [0, 2]),
        entry(0, [u32::MAX; 2]),
    ]);
    assert!(looped.aabb.iter().all(|entry| near(entry.bounds, face_box)));
}

/// The light grid of a Jedi Academy level whose world has bounds that are
/// not finite numbers (`fmt_ja::bsp::grid_layout`, finding 40 of the PR #767
/// review, proposed 2026-12-10, awaiting approval). No installs.
///
/// A world from 0 to a bound that is no number, or from minus infinity, has
/// no cells along that axis. It used to have one. A world from 0 to 10^20
/// in cells 1 wide has more cells along each axis than 64 bits hold. The
/// count is the most that 64 bits hold, and working it out no longer
/// overflows.
#[test]
fn ja_light_grid_unbounded_world() {
    approved_tests::init_stage_plugins();
    use fmt_ja::bsp::grid_layout;
    let cells = |min: [f32; 3], max: [f32; 3]| grid_layout([64.0, 64.0, 128.0], min, max).1;
    assert_eq!(cells([0.0; 3], [f32::NAN, 640.0, 1280.0]), [0, 11, 11]);
    assert_eq!(cells([f32::NEG_INFINITY, 0.0, 0.0], [640.0; 3]), [0, 11, 6]);
    let (_, huge) = grid_layout([1.0; 3], [0.0; 3], [1e20; 3]);
    assert_eq!(huge, [i64::MAX as usize; 3]);
}

/// Static models placed in a Jedi Academy level (`asset_ja::level`, finding
/// 41 of the PR #767 review, proposed 2026-12-10, awaiting approval), on a
/// level the test makes with one model of one tilted triangle. No installs.
///
/// The level places the model four times: as it is, mirrored by a scale of
/// -1 along its up axis, stretched by a scale of 4 along its forward axis,
/// and shrunk to 10⁻¹⁶ of its size and mirrored along its forward axis.
/// Each placed triangle's normals are at right angles to it. The stretched
/// model's normals used to lean along the stretch. Each placed triangle
/// faces the way its normals point. The mirrored model's triangle used to
/// face away from them. So did the shrunk one's, because the product of its
/// three scales, -10⁻⁴⁸, comes out as 0 in a float, and the model counted as
/// mirrored only when that product was below 0.
///
/// Four more of the level's static models are left out: one whose origin
/// is no number, one whose scale along an axis is 0, one whose scale along
/// an axis is 10⁻³⁹, and one whose height for its light is infinite. They
/// used to be placed, the first with corners at no number, the second flat
/// and the third with normals of no number, because 1 divided by 10⁻³⁹ is
/// too large for a float.
#[test]
fn ja_static_models_placed() {
    approved_tests::init_stage_plugins();
    use asset_ja::level::{Paint, level};
    use fmt_ja::bsp::Bsp;
    use fmt_ja::md3::{Md3, Surface};
    let placed = |more: &[(&str, &str)]| {
        let mut pairs = vec![
            ("classname", "misc_model_static"),
            ("model", "models/t.md3"),
        ];
        pairs.extend_from_slice(more);
        ja_entity(&pairs)
    };
    let bsp = Bsp {
        models: vec![ja_model([-512.0; 3], [512.0; 3], (0, 0), (0, 0))],
        entities: vec![
            ja_entity(&[("classname", "worldspawn")]),
            placed(&[("origin", "0 0 0")]),
            placed(&[("origin", "100 0 0"), ("modelscale_vec", "1 1 -1")]),
            placed(&[("origin", "200 0 0"), ("modelscale_vec", "4 1 1")]),
            placed(&[("origin", "nan 0 0")]),
            placed(&[("origin", "300 0 0"), ("modelscale_vec", "1 0 1")]),
            placed(&[
                ("origin", "0 0 0"),
                ("modelscale_vec", "-1e-16 1e-16 1e-16"),
            ]),
            placed(&[("origin", "500 0 0"), ("modelscale_vec", "1e-39 1 1")]),
            placed(&[("origin", "400 0 0"), ("zoffset", "inf")]),
        ],
        ..Bsp::default()
    };
    // A triangle on the plane x + z = 0.
    let md3 = |_: &str| {
        Some(Md3 {
            name: "t".to_string(),
            surfaces: vec![Surface {
                name: "t".to_string(),
                shaders: vec!["textures/probe/t".to_string()],
                positions: vec![[0.0, 0.0, 0.0], [16.0, 0.0, -16.0], [0.0, 16.0, 0.0]],
                normals: vec![
                    [
                        std::f32::consts::FRAC_1_SQRT_2,
                        0.0,
                        std::f32::consts::FRAC_1_SQRT_2
                    ];
                    3
                ],
                uvs: vec![[0.0, 0.0]; 3],
                triangles: vec![[0, 1, 2]],
            }],
        })
    };
    let made = level("probe", &bsp, &md3, &Paint::Shaders);
    assert_eq!(
        (made.tally.static_models, made.tally.static_missing),
        (4, 4)
    );
    // In 64-bit floats, so that the shrunk triangle's size does not come
    // out as 0.
    let wide = |v: [f32; 3]| v.map(f64::from);
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // For each triangle: the cosine between its face's normal, worked out
    // from its corners as they are wound, and its first corner's normal.
    let facing: Vec<f64> = (made.model.meshes.iter())
        .flat_map(|mesh| {
            mesh.indices.chunks(3).map(|corners| {
                let [a, b, c] = [0, 1, 2].map(|i| wide(mesh.positions[corners[i] as usize]));
                let (u, v) = (sub(b, a), sub(c, a));
                let face = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                let normal = wide(mesh.normals[corners[0] as usize]);
                dot(face, normal) / (dot(face, face) * dot(normal, normal)).sqrt()
            })
        })
        .collect();
    assert_eq!(facing.len(), 4, "{facing:?}");
    let first = facing[0].signum();
    assert!(
        facing
            .iter()
            .all(|cosine| (cosine * first - 1.0).abs() < 1e-4),
        "{facing:?}"
    );
}

/// The collision of a Jedi Academy level (`asset_ja::level_collision`,
/// finding 42 of the PR #767 review, proposed 2026-12-10, awaiting
/// approval), on a level the test makes. No installs.
///
/// The level's world has a box 128 units wide whose top is at height 0. An
/// entity names the world (`*0`) and gives it an origin 4,096 units away.
/// The box still stands where the world puts it, so a line down through
/// the middle of its top meets it. The origin used to move the whole world.
///
/// A door of the level is a curved surface of 3 by 3 points, 64 units
/// square, which opens 56 units along its width. Its triangles are now
/// solid, closed and open, as a door's brushes are. A line down through the
/// closed door meets it, and a line down where it lies once open does not.
/// With the door open, the first line no longer meets it, and the second
/// does. The triangles used to be left out, so the door was walked through.
///
/// The box is also the level's brush of 257 sides: its six and 251 more
/// that bound nothing. It is built, as the box is. A brush of more than 256
/// sides used to be left out, because its corners were sought among every
/// three of its sides, which takes time that grows with the fourth power
/// of the sides. A brush of 4,097 sides, more than the 4,096 a brush may
/// have, is still left out and counted.
#[test]
fn ja_level_collision_parts() {
    approved_tests::init_stage_plugins();
    use asset_ja::level_collision::collision;
    use collision::{CollisionWorld, Contents, Extents, UNIT};
    use fmt_ja::bsp::{
        Brush, BrushSide, Bsp, Plane, STOPS_ALL, STYLES, Shader, Surface, SurfaceKind, Vertex,
    };
    let plane = |normal: [f32; 3], dist: f32| Plane { normal, dist };
    // The box from -64 to 64 across and from -64 to 0 in height, and 4,091
    // more planes that bound nothing for the second and third brushes.
    let mut planes = vec![
        plane([1.0, 0.0, 0.0], 64.0),
        plane([-1.0, 0.0, 0.0], 64.0),
        plane([0.0, 1.0, 0.0], 64.0),
        plane([0.0, -1.0, 0.0], 64.0),
        plane([0.0, 0.0, 1.0], 0.0),
        plane([0.0, 0.0, -1.0], 64.0),
    ];
    planes.extend((1..=4091).map(|far| plane([1.0, 0.0, 0.0], 64.0 + far as f32)));
    let brush_sides: Vec<BrushSide> = (0..planes.len() as u32)
        .map(|plane| BrushSide { plane, shader: 0 })
        .collect();
    let vertex = |x: f32, y: f32| Vertex {
        position: [x, y, 200.0],
        st: [0.0; 2],
        lightmap_st: [[0.0; 2]; STYLES],
        normal: [0.0, 0.0, 1.0],
        color: [[255; 4]; STYLES],
    };
    let vertices: Vec<Vertex> = (0..9)
        .map(|at| vertex((at % 3) as f32 * 32.0, (at / 3) as f32 * 32.0))
        .collect();
    let bsp = Bsp {
        shaders: vec![Shader {
            name: "textures/probe/solid".into(),
            surface_flags: 0,
            content_flags: STOPS_ALL,
        }],
        planes,
        brushes: vec![
            Brush {
                sides: (0, 6),
                shader: 0,
            },
            Brush {
                sides: (0, 257),
                shader: 0,
            },
            Brush {
                sides: (0, 4097),
                shader: 0,
            },
        ],
        brush_sides,
        vertices,
        surfaces: vec![Surface {
            shader: 0,
            kind: SurfaceKind::Patch,
            vertices: (0, 9),
            indices: (0, 0),
            lightmaps: [None; STYLES],
            patch: (3, 3),
        }],
        models: vec![
            ja_model([-4096.0; 3], [4096.0; 3], (0, 0), (0, 3)),
            ja_model([0.0, 0.0, 200.0], [64.0, 64.0, 200.0], (0, 1), (0, 0)),
        ],
        entities: vec![
            ja_entity(&[("classname", "worldspawn")]),
            ja_entity(&[
                ("classname", "func_group"),
                ("model", "*0"),
                ("origin", "4096 0 0"),
            ]),
            ja_entity(&[("classname", "func_door"), ("model", "*1"), ("angle", "90")]),
        ],
        ..Bsp::default()
    };
    let mut made = collision(&bsp);
    // Whether a line down through (x, y), from 10 units above the height
    // `z` to 10 units under it, meets something solid.
    let meets = |level: &collision::Level, [x, y, z]: [f32; 3]| {
        let (above, below) = ([x, y, z + 10.0], [x, y, z - 10.0]);
        let met = level.trace(
            above.map(|part| part * UNIT),
            below.map(|part| part * UNIT),
            &Extents::POINT,
            Contents::SOLID,
        );
        met.fraction < 1.0
    };
    assert!(
        meets(&made.level, [0.0; 3]),
        "the world's box stands where it is"
    );
    assert_eq!(
        (made.tally.solid, made.tally.many_sides, made.tally.doors),
        (2, 1, 0),
        "{:?}",
        made.tally
    );
    assert!(made.tally.curve_triangles > 0, "{:?}", made.tally);
    // The door is the level's door 0. It lies from 0 to 64 along both
    // axes, and opens to lie from 56 to 120 along the second.
    let (closed, open) = ([16.0, 16.0, 200.0], [16.0, 100.0, 200.0]);
    assert_eq!(
        [meets(&made.level, closed), meets(&made.level, open)],
        [true, false],
        "the door closed"
    );
    assert!(made.level.set_state(0, 1));
    assert_eq!(
        [meets(&made.level, closed), meets(&made.level, open)],
        [false, true],
        "the door open"
    );
}

/// The doors and lifts of a Jedi Academy level by team, and a level drawn
/// by its rooms (`asset_ja::movers` and `asset_ja::level`, finding 81 of
/// the PR #767 review, proposed 2026-12-10, awaiting approval), on a level
/// the test makes. No installs.
///
/// A lift of the team `gate` comes first, then two doors of the team
/// `gate`, then a door of the team `GATE`. The two doors of `gate` are one
/// door of two parts, beside the lift. Each door used to look at the first
/// mover of its team only, the lift, and to start a door of its own. The
/// door of `GATE` is a door of its own, because the game compares teams'
/// names with their case (`G_FindTeams`). The fix of finding 81 compared
/// them without their case for a while, and joined it to the other two.
///
/// The level drawn as it is has a door model for each of its two doors.
/// Drawn by its rooms, it keeps its doors in its rooms and has no door
/// models. It used to give door models with no meshes.
#[test]
fn ja_door_teams_and_rooms() {
    approved_tests::init_stage_plugins();
    use asset_ja::level::{Paint, Palette, level};
    use asset_ja::level_rooms::{Cut, REST, RoomCuts, Shape};
    use asset_ja::movers::{Kind, doors, movers};
    use fmt_ja::bsp::Bsp;
    let model = |min: [f32; 3], max: [f32; 3]| ja_model(min, max, (0, 0), (0, 0));
    let mover = |class: &str, model: &str, team: &str| {
        ja_entity(&[("classname", class), ("model", model), ("team", team)])
    };
    let bsp = Bsp {
        models: vec![
            model([-4096.0; 3], [4096.0; 3]),
            model([0.0, 0.0, 0.0], [64.0, 64.0, 8.0]),
            model([100.0, 0.0, 0.0], [116.0, 64.0, 96.0]),
            model([100.0, 64.0, 0.0], [116.0, 128.0, 96.0]),
            model([100.0, 128.0, 0.0], [116.0, 192.0, 96.0]),
        ],
        entities: vec![
            ja_entity(&[("classname", "worldspawn")]),
            mover("func_plat", "*1", "gate"),
            mover("func_door", "*2", "gate"),
            mover("func_door", "*3", "gate"),
            mover("func_door", "*4", "GATE"),
        ],
        ..Bsp::default()
    };
    let found = movers(&bsp);
    let kinds: Vec<(Kind, usize)> = (found.iter())
        .map(|mover| (mover.kind, mover.parts.len()))
        .collect();
    assert_eq!(kinds, [(Kind::Lift, 1), (Kind::Door, 2), (Kind::Door, 1)]);
    assert_eq!(doors(&found).len(), 2);

    let no_static = |_: &str| None;
    assert_eq!(
        level("probe", &bsp, &no_static, &Paint::Shaders)
            .doors
            .len(),
        2
    );
    let cutter = RoomCuts {
        names: vec![REST.to_string(), "room".to_string()],
        cuts: vec![Cut {
            room: 1,
            shape: Shape {
                points: vec![[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 4.0, 0.0]],
                up: 2.0,
                down: 0.0,
                margin: 0.1,
            },
        }],
    }
    .cutter();
    let palette = Palette::of("probe");
    let by_rooms = level("probe", &bsp, &no_static, &Paint::Rooms(&cutter, &palette));
    assert!(by_rooms.doors.is_empty());
}

/// What a 2DA cell holds that may be a strref or a mod's own words, as the
/// galaxy map reads a planet's name (`ui::assets::strref_or_words`, finding
/// 83 of the PR #767 review, proposed 2026-12-10, awaiting approval). No
/// installs.
///
/// A cell that is a whole number and nothing else is a strref. A number
/// below 0 names no text. Any other cell is the words written in it, kept
/// whole. A planet named "3 Moons" used to be read as the strref 3, because
/// only the cell's leading digits were read.
///
/// The galaxy map's own call (`GuiAssets::cell_text_or_written`) is then
/// tried on a KOTOR install that the test makes in a temporary folder. It
/// has a talk table of three lines and a `planetary.2da` of five planets.
/// The cells `1` and `2` give the talk table's lines 1 and 2. The cells
/// `3 Moons` and `Dxun` give their own words, and the cell `-1` gives
/// nothing.
#[test]
fn strref_or_written_cell() {
    approved_tests::init_stage_plugins();
    use ui::assets::strref_or_words;
    let cases: [(&str, Result<Option<u32>, &str>); 6] = [
        ("38135", Ok(Some(38135))),
        (" 42 ", Ok(Some(42))),
        ("-1", Ok(None)),
        ("3 Moons", Err("3 Moons")),
        ("12abc", Err("12abc")),
        ("Dxun", Err("Dxun")),
    ];
    for (cell, wanted) in cases {
        assert_eq!(strref_or_words(cell), wanted, "{cell:?}");
    }

    // (the planet's name cell, the name the galaxy map shows)
    let planets = [
        ("1", Some("Dantooine")),
        ("3 Moons", Some("3 Moons")),
        ("-1", None),
        ("Dxun", Some("Dxun")),
        ("2", Some("Korriban")),
    ];
    let root = std::env::temp_dir().join(format!("kjk-planet-names-{}", std::process::id()));
    let mut assets = made_install(
        &root,
        &["Bad Strref", "Dantooine", "Korriban"],
        &[(
            "planetary.2da",
            planet_table(&planets.map(|(cell, _)| cell)),
        )],
    );
    for (row, (cell, wanted)) in planets.iter().enumerate() {
        let shown = assets.cell_text_or_written("planetary", row, "name");
        assert_eq!(
            shown.as_deref(),
            wanted.map(str::as_bytes),
            "the cell {cell:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// A KOTOR install made in the folder `root`: an empty `chitin.key`, a
/// talk table of `lines`, and `files` in its override folder. Opened for
/// the screens (`ui::assets::GuiAssets`).
fn made_install(
    root: &std::path::Path,
    lines: &[&str],
    files: &[(&str, Vec<u8>)],
) -> ui::assets::GuiAssets {
    use fmt_odyssey::tlk::{TEXT_PRESENT, Tlk, TlkEntry};
    use vfs::Game;
    let _ = std::fs::remove_dir_all(root);
    let over = root.join("override");
    std::fs::create_dir_all(&over).unwrap();
    let mut key = vec![0u8; 64];
    key[..8].copy_from_slice(b"KEY V1  ");
    key[16..20].copy_from_slice(&64u32.to_le_bytes());
    key[20..24].copy_from_slice(&64u32.to_le_bytes());
    std::fs::write(root.join("chitin.key"), key).unwrap();
    let tlk = Tlk {
        language: 0,
        entries: (lines.iter())
            .map(|line| TlkEntry {
                flags: TEXT_PRESENT,
                sound: String::new(),
                volume_variance: 0,
                pitch_variance: 0,
                text: line.as_bytes().to_vec(),
                sound_length: 0,
            })
            .collect(),
        lent: Default::default(),
    };
    std::fs::write(root.join("dialog.tlk"), tlk.write().unwrap()).unwrap();
    for (name, bytes) in files {
        std::fs::write(over.join(name), bytes).unwrap();
    }
    let install = vfs::Install {
        game: Game::Kotor1,
        root: root.to_path_buf(),
        data_root: root.to_path_buf(),
        source: vfs::Source::GogDefault,
        store: vfs::Store::Unknown,
        markers: Vec::new(),
        workshop: false,
        ja_mod: None,
    };
    let index = std::sync::Arc::new(vfs::DirIndex::of_install(&install).unwrap());
    let base =
        vfs::resolver::Resolver::base(Game::Kotor1, &index, vfs::resolver::TextureQuality::High)
            .unwrap();
    ui::assets::GuiAssets::with(Game::Kotor1, index, base)
}

/// A `planetary.2da` whose planets' names are `names`, one row each.
fn planet_table(names: &[&str]) -> Vec<u8> {
    fmt_odyssey::twoda::TwoDa {
        columns: vec![b"label".to_vec(), b"name".to_vec()],
        row_labels: (0..names.len())
            .map(|row| row.to_string().into_bytes())
            .collect(),
        cells: (names.iter().enumerate())
            .map(|(row, name)| {
                vec![
                    format!("planet{row}").into_bytes(),
                    name.as_bytes().to_vec(),
                ]
            })
            .collect(),
        column_separator: b'\t',
        row_separator: b'\t',
    }
    .write()
}

/// The level that a save or a game names, when the game's folder has no
/// such level (`vfs::resolver::ResolveError::missing_module`), Neon's
/// finding 10 of the M1 review, proposed 2026-12-10, awaiting approval. No
/// installs.
///
/// The words of a missing level's error give its name, on their own and
/// inside the longer words of a load that failed. Every other error gives
/// none: a damaged `chitin.key`, a profile's error, and words that name a
/// module but not its missing files.
#[test]
fn missing_level_named() {
    approved_tests::init_stage_plugins();
    use vfs::resolver::ResolveError;
    let gone = ResolveError::NoSuchModule("kjk_gone".to_string()).to_string();
    let cases = [
        (gone.clone(), Some("kjk_gone")),
        (format!("loading the save: {gone}"), Some("kjk_gone")),
        (ResolveError::Chitin("bad".to_string()).to_string(), None),
        (ResolveError::Profile("bad".to_string()).to_string(), None),
        ("no module kjk_gone was asked for".to_string(), None),
    ];
    for (text, wanted) in cases {
        assert_eq!(ResolveError::missing_module(&text), wanted, "{text:?}");
    }
}

/// The message a player sees when the level of a game they start is
/// missing (`kjk_game::session_flow::mod_gone`), Claude's finding 8 of the
/// M1 review, proposed 2026-12-10, awaiting approval. The game is built
/// only with `--features rig`. No installs.
///
/// A save whose level is missing says it can't load the save and names the
/// level. A hosted new game loads no save. Its message says it can't start
/// the new game and names the level, where it used to say "Can't load
/// save" too. Any other error is shown as it is.
#[cfg(feature = "rig")]
#[test]
fn missing_level_message() {
    approved_tests::init_stage_plugins();
    use kjk_game::session_flow::mod_gone;
    let gone = vfs::resolver::ResolveError::NoSuchModule("kjk_gone".to_string()).to_string();
    let saved = mod_gone(gone.clone(), true);
    assert!(saved.starts_with("Can't load save"), "{saved}");
    assert!(saved.contains("\"kjk_gone\""), "{saved}");
    let new_game = mod_gone(gone, false);
    assert!(!new_game.starts_with("Can't load save"), "{new_game}");
    assert!(
        new_game.starts_with("Can't start the new game"),
        "{new_game}"
    );
    assert!(new_game.contains("\"kjk_gone\""), "{new_game}");
    for saved in [true, false] {
        assert_eq!(
            mod_gone("the port is taken".to_string(), saved),
            "the port is taken"
        );
    }
}

/// The floors of a Jedi Academy level joined for walking
/// (`collision::nav::NavMesh::build_stepped` and `NavMesh::bridge`), Neon's
/// finding 10 of the M1 review, proposed 2026-12-10, awaiting approval. On
/// floors the test makes, with no installs.
///
/// Two floors 2 metres square meet along one line, the second a step of
/// 0.4 metres higher, with no slope between them, as a Jedi Academy
/// level's stairs do. A mesh joined only up to KOTOR's 0.3 metres keeps
/// them apart. A mesh built to join steps up to 0.45 metres joins them,
/// and one built to join up to 0.35 metres does not.
///
/// Two floors at one height with a gap of 0.2 metres between them are two
/// islands. Bridged over gaps of up to 0.3 metres, in a level with nothing
/// in the way, they become one. A wall standing in the gap keeps them
/// apart. A gap of 0.5 metres is too wide to bridge.
#[test]
fn ja_floors_stepped_and_bridged() {
    approved_tests::init_stage_plugins();
    use collision::nav::{DEFAULT_WALK_RADIUS_M, NavMesh};
    use collision::{Contents, LevelBuilder, Tag};
    let (radius, walk) = (0.2, DEFAULT_WALK_RADIUS_M);
    // A floor 2 metres deep from x0 to x1, at the height z.
    let floor = |x0: f32, x1: f32, z: f32| {
        [
            [[x0, 0.0, z], [x1, 0.0, z], [x1, 2.0, z]],
            [[x0, 0.0, z], [x1, 2.0, z], [x0, 2.0, z]],
        ]
    };
    let two = |second: [[[f32; 3]; 3]; 2]| -> Vec<[[f32; 3]; 3]> {
        floor(0.0, 2.0, 0.0).into_iter().chain(second).collect()
    };
    let stairs = two(floor(2.0, 4.0, 0.4));
    // (the highest step joined, the islands)
    for (seam_rise, islands) in [(0.3, 2), (0.45, 1), (0.35, 2)] {
        let mesh = NavMesh::build_stepped(&stairs, radius, walk, seam_rise);
        assert_eq!(mesh.ja_islands, islands, "steps joined up to {seam_rise} m");
    }

    let open = LevelBuilder::new().build();
    let mut walled = LevelBuilder::new();
    walled.aabb(
        [2.05, -1.0, -1.0],
        [2.15, 3.0, 3.0],
        Tag::level(Contents::SOLID, 0),
    );
    let walled = walled.build();
    // (the second floor's near edge, the level, the joins made, the islands)
    for (near, level, joins, islands) in
        [(2.2, &open, 1, 1), (2.2, &walled, 0, 2), (2.5, &open, 0, 2)]
    {
        let mut mesh =
            NavMesh::build_stepped(&two(floor(near, near + 2.0, 0.0)), radius, walk, 0.45);
        assert_eq!(mesh.ja_islands, 2, "a gap from 2 to {near}");
        assert_eq!(
            mesh.bridge(level, 0.3, 0.45),
            joins,
            "a gap from 2 to {near}"
        );
        assert_eq!(mesh.ja_islands, islands, "a gap from 2 to {near}");
    }
}

/// What a command line of `kjk` asks for by name or by point
/// (`kjk::asked`, the launcher's library), the call sites of finding 86 of the PR #767 review,
/// Claude's findings 5 and 10 of the M1 review and Neon's finding 10,
/// proposed 2026-12-10, awaiting approval. The launcher is built only with
/// `--features rig`. No installs.
///
/// Each line is parsed as `kjk` parses its own, and the name is worked out
/// by the function its command uses. `try-script`, `script compile` and
/// `script decompile` take a script's name lowercased, with one extension
/// of the script's type taken off. `try-conversation` takes a
/// conversation's name the same way. It used to lowercase the name only,
/// so `Kje_Talk.DLG` was looked for as `kje_talk.dlg`, which no install
/// has. `collision walk` takes points with numbers below 0 for `--from`
/// and `--to`. A point of two numbers, and a `--from` with no `--to`, are
/// refused.
#[cfg(feature = "rig")]
#[test]
fn command_line_asks() {
    approved_tests::init_stage_plugins();
    use kjk::Asked;
    let walk = |from: &'static str, to: &'static str| {
        [
            "collision",
            "walk",
            "k1",
            "end_m01aa",
            "--from",
            from,
            "--to",
            to,
        ]
    };
    let cases: [(&[&str], Asked); 8] = [
        (
            &["try-script", "k1", "end_m01aa", "K_Inc.NCS"],
            Asked::Compiled("k_inc".into()),
        ),
        (
            &["script", "compile", "k1", "KJK_Hoth.Nss"],
            Asked::Source("kjk_hoth".into()),
        ),
        (
            &["script", "decompile", "k1", "K_AI_Master.ncs"],
            Asked::Compiled("k_ai_master".into()),
        ),
        (
            &[
                "try-conversation",
                "k1",
                "end_m01aa",
                "Kje_Talk.DLG",
                "--on",
                "kje_owner",
            ],
            Asked::Conversation("kje_talk".into()),
        ),
        (
            &[
                "try-conversation",
                "k1",
                "end_m01aa",
                "a.dlg.dlg",
                "--on",
                "kje_owner",
            ],
            Asked::Conversation("a.dlg".into()),
        ),
        (
            &walk("-1.5,2,-0.25", "1,-2,0"),
            Asked::Walk(Some(([-1.5, 2.0, -0.25], [1.0, -2.0, 0.0]))),
        ),
        (&["collision", "walk", "k1", "end_m01aa"], Asked::Walk(None)),
        (&["extract", "k1", "appearance.2da"], Asked::Other),
    ];
    for (line, wanted) in cases {
        assert_eq!(kjk::asked(line), Ok(wanted), "{line:?}");
    }
    let refused: [&[&str]; 2] = [
        &walk("-1,2", "1,2,3"),
        &["collision", "walk", "k1", "end_m01aa", "--from", "-1,2,3"],
    ];
    for line in refused {
        assert!(kjk::asked(line).is_err(), "{line:?}");
    }
}

/// The `edit` command of a `--cmds` script, which only a run that reads
/// edit requests takes (`console::parse_with_edits`), Claude's finding 6
/// of the M1 review, proposed 2026-12-10, awaiting approval. The launcher
/// is built only with `--features rig`.
///
/// No run of `kjk` reads edit requests. kjk Studio starts to, in milestone
/// M4 of its port. So the console's table of commands, which the in-game
/// console and its help show, has no `edit`. A script that `kjk play`
/// reads (`kjk::cmds_script`) refuses an `edit` line, where the line
/// used to be taken and then do nothing. The same script without the line
/// is taken. A script parsed for a run that reads edit requests takes it.
/// The check of a refused line reads the mods' tables of the KOTOR
/// installs, when there are any.
#[cfg(feature = "rig")]
#[test]
fn edit_needs_an_edit_reader() {
    approved_tests::init_stage_plugins();
    let table = commands::table();
    assert!(
        (table.iter()).all(
            |spec| spec.name != "edit" && spec.aliases.iter().all(|alias| alias.name != "edit")
        ),
        "the console's table lists edit"
    );
    let line = "edit select creature 0";
    assert_eq!(
        console::parse(line).unwrap(),
        [console::Command::Line(line.to_string())]
    );
    let refused = kjk::cmds_script(&format!("wait 2f; {line}; quit")).unwrap_err();
    assert!(refused.contains("edit"), "{refused}");
    assert_eq!(kjk::cmds_script("wait 2f; quit").unwrap().len(), 2);
    assert_eq!(
        console::parse_with_edits(line).unwrap(),
        [console::Command::Edit(
            ["select", "creature", "0"].map(String::from).to_vec()
        )]
    );
}

/// The script a player names to `kjk try-script`, `kjk script compile` and
/// `kjk script decompile` (`fmt_odyssey::ResType::named`, the M1 part of
/// finding 86 of the PR #767 review, proposed 2026-12-10, awaiting
/// approval). No installs.
///
/// A name is lowercased, and one extension of the script's type is taken
/// off its end, whatever its case. `K_Inc.NCS` names the compiled script
/// `k_inc`. It used to name `k_inc.ncs`, because the extension was taken off
/// before the name was lowercased. Another type's extension stays.
#[test]
fn script_names_as_given() {
    approved_tests::init_stage_plugins();
    use fmt_odyssey::ResType;
    let cases = [
        (ResType::NCS, "K_Inc.NCS", "k_inc"),
        (ResType::NCS, "k_inc.ncs", "k_inc"),
        (ResType::NCS, "k_inc", "k_inc"),
        (ResType::NCS, "a.ncs.ncs", "a.ncs"),
        (ResType::NSS, "KJK_Hoth.Nss", "kjk_hoth"),
        (ResType::NSS, "kjk_hoth.ncs", "kjk_hoth.ncs"),
    ];
    for (restype, given, wanted) in cases {
        assert_eq!(restype.named(given), wanted, "{given:?}");
    }
}
