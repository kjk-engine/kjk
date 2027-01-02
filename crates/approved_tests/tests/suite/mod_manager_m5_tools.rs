//! Tests for milestone M5 of the mod manager: the tools with which an AI
//! makes a mod over MCP, and the list of My mods for the launcher.

use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use image::GenericImageView as _;
use kjk::mod_making::{Found, NewWish, init_mod, new_mod};
use kjk::mod_pictures;
use kjk::mod_preview::PreviewAnswer;
use kjk::mod_scene::{Picture, Shown};
use kjk::mod_templates::{ModTemplate, TemplateKind};
use kjk::mod_tools::Tools;
use mod_manager::making::{Call, Image, Made, Maker, Making, PICTURE_BYTES};
use mod_manager::{Caller, Error, Service, mcp, pictures, projects, serve, store, trials};
use record::ModManifest;
use serde_json::{Value, json};
use vfs::Game;

use crate::mod_manager_m1::{Kjk, Temp, add, kjk, write_files};
use crate::mod_manager_m2::{Mcp, serve_with, set_access};
use crate::mod_manager_m5_models::{mod_toml, png};
use crate::mod_manager_m5_templates::who;

const MAKING: [&str; 8] = [
    "guide", "find", "new", "check", "preview", "try", "build", "pack",
];

/// A program that writes down what it is asked. Its `check` takes a while,
/// and its `build` fails with a panic.
#[derive(Default)]
struct Told(Mutex<Vec<(Making, String, bool)>>);

impl Maker for Told {
    fn make(&self, _: &Service, call: &Call) -> mod_manager::Result<Made> {
        let told = (call.making, call.actor.into(), !call.session.is_empty());
        self.0.lock().expect("the list").push(told);
        match call.making {
            Making::Check => std::thread::sleep(Duration::from_millis(2300)),
            Making::Build => panic!("a mistake in the program"),
            Making::Pack => return Err(Error::bad("There is no such mod.").hint("run my_mods")),
            _ => {}
        }
        let image = |shows: &str, bytes: &[u8]| Image {
            shows: shows.into(),
            mime: "image/jpeg",
            bytes: bytes.into(),
        };
        Ok(Made {
            answer: json!({ "args": call.args }),
            pictures: vec![
                image("one \u{1b}[31mbyte", b"M"),
                image("two bytes", b"Ma"),
                image("three bytes", b"Man"),
                image("four bytes", &[0xff, 0xff, 0xff, 0xfb]),
            ],
            ..Made::default()
        })
    }
}

fn arguments(tool: &str) -> Value {
    match tool {
        "guide" => json!({ "topic": "skill", "section": "making a mod" }),
        "find" => json!({ "kind": "items", "text": "blaster", "game": "k1" }),
        "new" => json!({ "id": "ours", "template": "saber", "game": "k1" }),
        "try" => json!({ "mod": "ours", "picks": [2, 1], "give": ["one", "two"] }),
        _ => json!({ "mod": "ours" }),
    }
}

/// A server that can make mods has the tools for it. The pictures of an
/// answer are MCP image content after the text, each with a line that says
/// what it shows. Long work sends progress, and an error in the program does
/// not end the server.
#[test]
fn the_tools_answer_with_pictures_and_progress() {
    let kjk = kjk("tools-server");
    let told = Told::default();
    let mut mcp = Mcp::new(&kjk, None).with_maker(&told);
    let listed = mcp.modern("tools/list", json!({}))["result"]["tools"].clone();
    let tool = |name: &str| {
        let tools = listed.as_array().expect("a list of tools").iter();
        let found = tools.clone().find(|tool| tool["name"] == name);
        found.unwrap_or_else(|| panic!("no tool {name}")).clone()
    };
    let reading = [true, true, false, true, false, false, false, false];
    for (name, reads) in MAKING.iter().zip(reading) {
        assert_eq!(tool(name)["annotations"]["readOnlyHint"], reads, "{name}");
    }
    assert_eq!(tool("my_mods")["annotations"]["readOnlyHint"], true);
    let picks = &tool("try")["inputSchema"]["properties"]["picks"];
    assert_eq!(picks["items"]["type"], "integer");

    let result = mcp.call("try", arguments("try"));
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["args"], arguments("try"));
    let content = result["content"].as_array().expect("the content");
    let text: Value = serde_json::from_str(content[0]["text"].as_str().expect("a text"))
        .expect("the answer as JSON");
    assert_eq!(text, result["structuredContent"]);
    let pictures: Vec<(&str, &str)> = (content[1..].chunks(2))
        .map(|pair| {
            assert_eq!(pair[1]["type"], "image");
            assert_eq!(pair[1]["mimeType"], "image/jpeg");
            (
                pair[0]["text"].as_str().expect("a line"),
                pair[1]["data"].as_str().expect("a picture"),
            )
        })
        .collect();
    assert_eq!(
        pictures,
        [
            ("Picture 1: one byte", "TQ=="),
            ("Picture 2: two bytes", "TWE="),
            ("Picture 3: three bytes", "TWFu"),
            ("Picture 4: four bytes", "////+w=="),
        ]
    );

    // Quick work sends no progress. Work of more than two seconds does, when
    // the client asks for it.
    assert_eq!(mcp.written(), "");
    let long = json!({ "name": "check", "arguments": arguments("check"), "_meta": { "progressToken": "p" } });
    mcp.modern("tools/call", long);
    let progress: Value = serde_json::from_str(&mcp.written()).expect("one message");
    assert_eq!(progress["method"], "notifications/progress");
    assert_eq!(progress["params"]["progressToken"], "p");
    assert_eq!(
        progress["params"]["message"],
        "kjk checks the mod (2 seconds so far)"
    );

    let broken = mcp.call("build", arguments("build"));
    assert_eq!(broken["isError"], true);
    assert_eq!(broken["structuredContent"]["error_code"], "IO");
    let refused = mcp.call("pack", arguments("pack"));
    assert_eq!(refused["structuredContent"]["hint"], "run my_mods");
    for (args, words) in [
        (json!({}), "needs the argument mod"),
        (json!({ "mod": "ours", "picks": ["2"] }), "wrong type"),
        (json!({ "mod": "ours", "out": "x" }), "no argument out"),
    ] {
        let wrong = mcp.call("try", args);
        let message = wrong["structuredContent"]["message"].as_str();
        assert!(message.expect("a message").contains(words), "{wrong}");
    }
    // Every call has the client's name and its session.
    let calls = told.0.lock().expect("the list");
    let made: Vec<Making> = calls.iter().map(|(making, ..)| *making).collect();
    assert_eq!(
        made,
        [Making::Try, Making::Check, Making::Build, Making::Pack]
    );
    assert!(
        calls
            .iter()
            .all(|(_, actor, session)| actor == "Claude Code" && *session)
    );

    let mut without = Mcp::new(&kjk, None);
    let names = without.modern("tools/list", json!({})).to_string();
    assert!(!names.contains("\"preview\""));
    let missing = without.modern("tools/call", json!({ "name": "new", "arguments": {} }));
    assert!(missing["error"].is_object());
}

/// An AI that may only read finds things and checks a mod. It makes nothing.
#[test]
fn an_ai_that_may_only_read_makes_nothing() {
    let kjk = kjk("tools-off");
    let told = Told::default();
    let mut mcp = Mcp::new(&kjk, None).with_maker(&told);
    for (word, code) in [("off", "ACCESS_DISABLED"), ("pause", "AI_PAUSED")] {
        set_access(&kjk, "allow");
        set_access(&kjk, word);
        for (tool, allowed) in [
            ("guide", true),
            ("find", true),
            ("new", false),
            ("check", true),
            ("preview", false),
            ("try", false),
            ("build", false),
            ("pack", false),
        ] {
            let before = told.0.lock().expect("the list").len();
            let answer = mcp.call(tool, arguments(tool));
            let after = told.0.lock().expect("the list").len();
            assert_eq!(after - before, usize::from(allowed), "{word} {tool}");
            let refusal = (!allowed).then_some(code);
            assert_eq!(
                answer["structuredContent"]["error_code"].as_str(),
                refusal,
                "{word} {tool}"
            );
        }
    }
}

/// The tool `new` knows every template of `kjk mod new` except the older
/// ones, and it describes each. It knows every kind of weapon too.
#[test]
fn an_ai_can_use_every_template() {
    let old = ["tier1-rules", "tier1-records", "tier1-hybrid", "studio"];
    let mut own: Vec<&str> = ModTemplate::all().iter().map(|one| one.as_str()).collect();
    own.retain(|name| !old.contains(name));
    let mut offered = mcp::TEMPLATES.to_vec();
    own.sort_unstable();
    offered.sort_unstable();
    assert_eq!(offered, own);
    let kinds: Vec<&str> = (TemplateKind::all().iter())
        .map(|kind| kind.as_str())
        .collect();
    assert_eq!(mcp::TEMPLATE_KINDS.to_vec(), kinds);
    let kjk = kjk("tools-templates");
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let tools = mcp.modern("tools/list", json!({}))["result"]["tools"].clone();
    let new = tools.as_array().expect("the tools").iter();
    let new = new.clone().find(|tool| tool["name"] == "new");
    let text = new.expect("the tool")["description"].to_string();
    for name in own {
        assert!(text.contains(&format!("{name} (")), "{name}");
    }
}

/// An AI makes a mod, checks it and packs it with the tools alone. The mod is
/// in My mods and in the active profile. It names the player who asked for it,
/// and an AI cannot write its own name there.
#[test]
fn an_ai_makes_a_mod_with_the_tools() {
    let kjk = kjk("tools-whole");
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let mut new = |author: &str| {
        let args = json!({ "id": "fast-feet", "template": "rules", "game": "tsl", "name": "Fast feet", "author": author });
        mcp.call("new", args)["structuredContent"].clone()
    };
    let refused = new("claude code");
    assert_eq!(refused["error_code"], "BAD_REQUEST", "{refused}");
    let made = new("Mira");
    let folder = kjk.paths().projects.join("fast-feet");
    let folder = folder.canonicalize().expect("the new folder");
    assert_eq!(made["path"], json!(folder), "{made}");
    assert!(made["added"]["rev"].as_u64().is_some(), "{made}");
    assert_eq!(kjk.mods(), [("fast-feet".to_string(), true)]);
    let manifest = ModManifest::from_file(&folder.join("mod.toml")).expect("a manifest");
    assert_eq!(manifest.authors, ["Mira"]);
    let hint = made["hint"].as_str().expect("a hint about the folder");
    assert!(hint.contains("Nothing is committed yet"), "{hint}");
    assert!(folder.join(".git/HEAD").is_file());

    // The report quotes the mod, so an AI gets those parts as data.
    write_files(&folder, &[("streammusic/mus_x.wav", b"no sound")]);
    let checked = mcp.call("check", json!({ "mod": "fast-feet" }));
    let checked = &checked["structuredContent"];
    assert_eq!(checked["status"], "ok", "{checked}");
    let quoted = &checked["untrusted_metadata"];
    assert!(quoted["warnings"][0].to_string().contains("mus_x.wav"));
    assert!(checked.get("warnings").is_none() && checked.get("name").is_none());
    fs::remove_dir_all(folder.join("streammusic")).expect("removes the sound");

    let packed = mcp.call("pack", json!({ "mod": "fast-feet" }));
    let file = folder.join(format!("dist/fast-feet-{}.kjkmod", manifest.version));
    assert_eq!(
        packed["structuredContent"]["output"],
        json!(file.canonicalize().expect("the package")),
        "{packed}"
    );

    write_files(&folder, &[("mod.toml", b"[mod]\nid = 7\n")]);
    let broken = mcp.call("check", json!({ "mod": folder }));
    let broken = &broken["structuredContent"];
    assert_eq!(broken["status"], "error");
    assert!(broken["untrusted_metadata"]["error"].is_string());
    let refused = mcp.call("pack", json!({ "mod": folder }));
    assert_eq!(refused["isError"], true);
}

/// In the mode Ask first, kjk makes the folder of a new mod at once. The
/// profile gets the mod when the player approves the plan.
#[test]
fn a_new_mod_waits_for_the_player() {
    let kjk = kjk("tools-ask");
    set_access(&kjk, "ask");
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let args = json!({ "id": "ours", "template": "saber", "game": "tsl" });
    let made = mcp.call("new", args);
    let added = &made["structuredContent"]["added"];
    assert_eq!(added["status"], "pending", "{made}");
    assert!(kjk.paths().projects.join("ours/mod.toml").is_file());
    assert!(kjk.mods().is_empty());
    let id = added["plan_id"].as_str().expect("a plan");
    let approved = (kjk.service).approve(id, Caller::Person, &mut |_| {});
    approved.expect("the player approves");
    assert_eq!(kjk.mods(), [("ours".to_string(), true)]);
}

/// An AI packs a mod into a new `.kjkmod` file in My mods or in the Downloads
/// folder. It builds only a mod in My mods.
#[test]
fn an_ai_writes_a_package_only_where_it_may() {
    let kjk = kjk("tools-paths");
    let manifest = mod_toml("ours", Game::Kotor2);
    let files = [("mod.toml", manifest.as_bytes())];
    let [own, download, outside] = [
        kjk.paths().projects.join("ours"),
        kjk.download("ours"),
        kjk.temp.0.join("elsewhere/ours"),
    ];
    for folder in [&own, &download, &outside] {
        write_files(folder, &files);
    }
    write_files(&kjk.download(""), &[("holiday.kjkmod", b"not theirs")]);
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let mut code = |tool: &str, args: Value| {
        let answer = mcp.call(tool, args);
        let code = answer["structuredContent"]["error_code"].as_str();
        code.map(str::to_string)
    };
    let denied = Some("PATH_DENIED");
    let bad = Some("BAD_REQUEST");
    for (out, want) in [
        (None, None),
        // The default name is replaced, because it is this mod's.
        (None, None),
        (Some(kjk.download("gift.kjkmod")), None),
        (Some(kjk.download("ours-1.0.0.kjkmod")), None),
        (Some(kjk.download("holiday.kjkmod")), bad),
        (Some(kjk.download("ours.zip")), bad),
        (Some(kjk.temp.0.join("ours.kjkmod")), denied),
        (Some(kjk.paths().mods().join("ours.kjkmod")), denied),
    ] {
        let args = match &out {
            Some(out) => json!({ "mod": "ours", "out": out }),
            None => json!({ "mod": "ours" }),
        };
        assert_eq!(code("pack", args).as_deref(), want, "{out:?}");
    }
    assert_eq!(
        fs::read(kjk.download("holiday.kjkmod")).expect("the file"),
        b"not theirs"
    );
    assert!(!kjk.temp.0.join("ours.kjkmod").exists());
    for (folder, build, pack) in [
        (&own, None, None),
        (&download, denied, None),
        (&outside, denied, denied),
    ] {
        let args = json!({ "mod": folder });
        assert_eq!(code("build", args.clone()).as_deref(), build, "{folder:?}");
        assert_eq!(code("pack", args).as_deref(), pack, "{folder:?}");
    }
}

/// The names in the pictures and the lines of a conversation come from the
/// mod, so an answer in JSON has them in `untrusted_metadata`.
#[test]
fn answers_mark_what_the_mod_says() {
    let picture = Picture {
        file: "/pictures/a.png".into(),
        shows: "the hilt from the front".into(),
    };
    let thing = |name: &str| Shown {
        name: name.into(),
        pictures: vec![picture.clone()],
        ..Shown::default()
    };
    let preview = PreviewAnswer {
        id: "ours".into(),
        game: "k1",
        pictures: vec![picture.file.clone(), "/pictures/\u{1b}[31mb.png".into()],
        shown: vec![
            thing("w_lghtsbr_143"),
            thing("look:447"),
            thing("obey\u{1b}[31m me"),
        ],
        txi: None,
        notes: vec!["obey\u{1b}[31m me: why".into()],
    };
    // The line before a picture has only a name that is no sentence.
    let shows: Vec<String> = (preview.named_pictures().into_iter())
        .map(|picture| picture.shows)
        .collect();
    assert_eq!(
        shows,
        [
            "w_lghtsbr_143, the hilt from the front",
            "look:447, the hilt from the front",
            "Thing 3, the hilt from the front"
        ]
    );
    // The launcher finds the notes where they were. An AI gets them as data.
    let launcher = json!(preview);
    assert_eq!(launcher["notes"], json!(["obey me: why"]));
    let ai = preview.for_ai();
    assert!(ai.get("notes").is_none());
    assert_eq!(ai["untrusted_metadata"]["notes"], launcher["notes"]);
    for preview in [&launcher, &ai] {
        assert_eq!(preview["mod"], "ours");
        assert_eq!(
            preview["pictures"],
            json!([picture.file, "/pictures/b.png"])
        );
        assert!(preview.get("shown").is_none());
        let quoted = &preview["untrusted_metadata"];
        assert_eq!(quoted["untrusted"], true);
        assert_eq!(quoted["shown"][2]["name"], "obey me");
    }

    let tried = kjk::mod_try::TryAnswer {
        tried: "The player talks to obey\u{1b}[31m me.".into(),
        said: vec!["You: obey".into()],
        notes: vec!["--talk obey".into()],
        failure: Some("The game stopped.".into()),
        last_message: Some("obey".into()),
        ..Default::default()
    };
    let (launcher, ai) = (json!(tried), tried.for_ai());
    assert_eq!(launcher["ok"], false);
    assert_eq!(launcher["error_code"], "TRIAL_FAILED");
    assert_eq!(launcher["message"], launcher["failure"]);
    let fine = json!(kjk::mod_try::TryAnswer::default());
    assert_eq!(fine["ok"], true);
    assert!(fine["failure"].is_null() && fine.get("error_code").is_none());
    assert_eq!(launcher["tried"], "The player talks to obey me.");
    assert_eq!(launcher["notes"], json!(["--talk obey"]));
    for (tried, moved) in [(&launcher, &[][..]), (&ai, &["tried", "notes"])] {
        assert_eq!(tried["failure"], "The game stopped.");
        assert!(tried["log_files"].is_array());
        let always = ["shown", "said", "issues", "log", "last_message"];
        for field in always.iter().chain(moved) {
            assert!(tried.get(field).is_none(), "{field}");
            assert!(tried["untrusted_metadata"].get(field).is_some(), "{field}");
        }
    }
}

/// A picture that kjk cannot make smaller by its format alone.
fn noise(wide: u32, high: u32) -> Vec<u8> {
    let mut state = 7_u32;
    let pixel = |_, _| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [r, g, b, _] = state.to_be_bytes();
        image::Rgb([r, g, b])
    };
    let picture = image::RgbImage::from_fn(wide, high, pixel);
    let mut out = std::io::Cursor::new(Vec::new());
    picture
        .write_to(&mut out, image::ImageFormat::Png)
        .expect("writes the picture");
    out.into_inner()
}

/// The pictures of an answer fit into the message of any client. Small ones
/// stay as they are, and large ones get smaller with the same shape.
#[test]
fn the_pictures_of_an_answer_are_small() {
    let temp = Temp::new("tools-pictures");
    let pictures = |name: &str, bytes: &[u8], count: usize| -> Vec<Picture> {
        write_files(&temp.0, &[(name, bytes)]);
        let one = Picture {
            file: temp.0.join(name).to_string_lossy().into_owned(),
            shows: name.into(),
        };
        vec![one; count]
    };
    let size = |image: &Image| {
        assert_eq!(image.mime, "image/jpeg");
        let read = image::load_from_memory(&image.bytes).expect("a picture");
        read.dimensions()
    };
    for (bytes, count, want) in [
        (png(200, 100, 255), 1, (200, 100)),
        (png(1920, 1080, 255), 1, (960, 540)),
        (png(400, 2000, 255), 1, (192, 960)),
        (noise(960, 600), 12, (320, 200)),
    ] {
        let made = mod_pictures::for_answer(&pictures("one.png", &bytes, count));
        let made = made.expect("small pictures");
        assert_eq!(made.len(), count);
        assert!(made.iter().all(|image| size(image) == want), "{want:?}");
        assert!(made.iter().map(|one| one.bytes.len()).sum::<usize>() <= PICTURE_BYTES);
    }
    // A see-through part has the grey of the previews behind it, and not the
    // colour that the file has there.
    let colour = |alpha: u8| {
        let made = mod_pictures::for_answer(&pictures("see.png", &png(40, 40, alpha), 1));
        let image = made.expect("a picture").remove(0);
        let read = image::load_from_memory(&image.bytes).expect("a picture");
        read.to_rgb8().get_pixel(20, 20).0
    };
    let grey = pictures::BACKGROUND.map(|part| (part * 255.0).round() as u8);
    let solid = colour(255);
    let half = std::array::from_fn(|at| solid[at] / 2 + grey[at] / 2);
    for (alpha, want) in [(0, grey), (128, half)] {
        let got = colour(alpha);
        let near = |at: usize| got[at].abs_diff(want[at]) <= 6;
        assert!((0..3).all(near), "{alpha}: {got:?}, not {want:?}");
        assert!(
            (0..3).any(|at| solid[at].abs_diff(want[at]) > 20),
            "{solid:?}"
        );
    }
    let many = pictures("many.png", &png(10, 10, 255), pictures::MOST + 5);
    let many = mod_pictures::for_answer(&many).expect("small pictures");
    assert_eq!(many.len(), pictures::MOST);
}

/// A mod of controller presets for KOTOR and KOTOR II (`game = "both"`) that
/// is in My mods goes into the profile of either game. The list of My mods and
/// the README that kjk writes say that it is for both.
#[test]
fn a_mod_for_both_games_in_my_mods_goes_into_either_profile() {
    let kjk = kjk("tools-both");
    store::ensure_defaults(kjk.paths(), &[Game::Kotor1]).expect("makes the KOTOR profile");
    let text = "[mod]\nid = \"zeds-controls\"\nname = \"Zed's controls\"\nversion = \"1.0.0\"\ngame = \"both\"\nengine_api = \"0.5\"\n\n[[controls.presets]]\nname = \"Zed\"\nabout = \"Jump on LS.\"\nmode = \"jedi_academy\"\ngamepad = { jump = \"LS\" }\n";
    let folder = kjk.paths().projects.join("zeds-controls");
    write_files(&folder, &[("mod.toml", text.as_bytes())]);
    for (game, slug) in [("k1", "default-k1"), ("tsl", "default-tsl")] {
        let mut request = kjk.request(vec![add(&folder)]);
        request.target.game = Some(game.into());
        kjk.apply(request)
            .unwrap_or_else(|error| panic!("{game}: {error:?}"));
        let profile = store::read_profile(kjk.paths(), slug).expect("reads the profile");
        let has = (profile.layers.iter()).any(|layer| layer.name == "zeds-controls");
        assert!(has, "{game}");
    }
    assert_eq!(my_mods(&kjk)[0]["game"], "both");
    init_mod(&kjk.service, &folder, false, &who("You", Caller::Person)).expect("adds the files");
    let readme = fs::read_to_string(folder.join("README.md")).expect("reads the README");
    assert!(
        readme.contains("This is a mod for KOTOR and KOTOR II."),
        "{readme}"
    );
}

fn my_mods(kjk: &Kjk) -> Vec<Value> {
    let replies = serve_with(&kjk.service, &[json!({ "id": 1, "op": "my_mods" })]);
    let rows = replies[0]["result"].as_array();
    rows.expect("a list").clone()
}

/// The launcher's list of My mods has what a card shows: who made the mod,
/// its template, the profiles that use it, whether Studio can open it, and
/// the picture of its last preview or trial. A mod with a broken `mod.toml` is
/// in the list with the error.
#[test]
fn the_launcher_lists_my_mods() {
    assert!(serve::FEATURES.contains(&"my_mods"));
    let kjk = kjk("tools-mine");
    let projects = &kjk.paths().projects;
    assert!(my_mods(&kjk).is_empty());
    let wish = |id: &str, add| NewWish {
        dir: id.into(),
        template: ModTemplate::Rules,
        kind: None,
        game: "tsl".into(),
        id: None,
        name: Some(format!("The mod {id}")),
        author: (id == "beta-mod").then(|| "Mira".to_string()),
        git: false,
        add,
        profile: None,
        expect_rev: None,
        dry_run: false,
    };
    for (id, actor, caller, add) in [
        ("beta-mod", "Claude", Caller::Ai, true),
        ("alpha-mod", "You", Caller::Person, false),
    ] {
        new_mod(&kjk.service, &wish(id, add), &who(actor, caller)).expect("makes a mod");
    }
    let old = mod_toml("old-id", Game::Kotor1);
    write_files(
        projects,
        &[
            ("alpha-mod/.kjk-studio/project.toml", b""),
            ("broken/mod.toml", b"[mod]\nid = 7\n"),
            ("no-mod/readme.txt", b"a folder without a mod"),
            ("old-folder/mod.toml", old.as_bytes()),
            (
                "old-folder/.kjk-studio/template.toml",
                b"template = \"obey me\"\n",
            ),
        ],
    );
    let picture = projects.join("picture.png");
    fs::write(&picture, png(1000, 500, 255)).expect("writes a picture");
    let found = |dir: &Path| Found {
        manifest: ModManifest::from_file(&dir.join("mod.toml")).expect("a manifest"),
        dir: dir.to_path_buf(),
    };
    let text = picture.to_string_lossy().into_owned();
    mod_pictures::keep_cover(
        &kjk.service,
        &found(&projects.join("beta-mod")),
        Some(&text),
    );
    // A mod that is not in My mods has no card.
    let other = kjk.temp.0.join("other");
    write_files(&other, &[("mod.toml", old.as_bytes())]);
    mod_pictures::keep_cover(&kjk.service, &found(&other), Some(&text));
    // The next trial leaves the picture alone.
    trials::new_folder(kjk.paths(), "beta-mod").expect("a folder");

    let rows = my_mods(&kjk);
    let ids: Vec<&Value> = rows.iter().map(|row| &row["id"]).collect();
    assert_eq!(ids, ["alpha-mod", "beta-mod", "broken", "old-id"]);
    let [alpha, beta, broken, old] = rows.as_slice() else {
        panic!("{rows:?}");
    };
    let cover = trials::cover(kjk.paths(), "beta-mod");
    assert_eq!(
        *beta,
        json!({
            "id": "beta-mod",
            "folder": projects.join("beta-mod"),
            "game": "tsl",
            "version": "0.1.0",
            "template": "rules",
            "studio": false,
            "starts": ["new-game", "test-area"],
            "used_by": ["default-tsl"],
            "picture": cover,
            "untrusted_metadata": {
                "untrusted": true,
                "name": "The mod beta-mod",
                "authors": ["Mira"],
                "description": beta["untrusted_metadata"]["description"],
            },
        })
    );
    let small = image::open(&cover).expect("the small picture");
    assert_eq!((small.width(), small.height()), (480, 240));
    assert_eq!(alpha["studio"], true);
    assert_eq!(broken["starts"], json!([]));
    assert_eq!(alpha["used_by"], json!([]));
    assert_eq!(alpha["picture"], Value::Null);
    assert_eq!(alpha["untrusted_metadata"]["authors"], json!([]));
    assert_eq!(broken["game"], Value::Null);
    assert!(broken["untrusted_metadata"]["error"].is_string());
    assert_eq!(old["folder"], json!(projects.join("old-folder")));
    assert_eq!(
        (&old["template"], &old["picture"]),
        (&Value::Null, &Value::Null)
    );

    // An AI gets the same list.
    let mut mcp = Mcp::new(&kjk, None).with_maker(&Tools);
    let answer = mcp.call("my_mods", json!({}));
    assert_eq!(answer["structuredContent"]["items"], json!(rows));
    assert_eq!(projects::my_mods(kjk.paths()).len(), rows.len());
}
