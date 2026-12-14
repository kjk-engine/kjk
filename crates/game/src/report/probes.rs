//! The probes of `report` (`kjk sim probes`, group "report").

use super::*;
use sim::probe::{Checks, check};

/// A Windows home and two others made from parts (a home with a space, a
/// name with letters past ASCII), so no personal path is written here.
fn homes() -> [(String, String); 3] {
    let windows = format!("C:{}Users{}Åsa", '\\', '\\');
    let linux = ["", "home", "zoë"].join("/");
    let mac = ["", "Users", "a b"].join("/");
    [
        (windows, "Åsa".into()),
        (linux, "zoë".into()),
        (mac, "a b".into()),
    ]
}

pub fn probes() -> Checks {
    let root = std::env::temp_dir().join(format!("kjk-report-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let checks = vec![
        ("scrub_homes", scrubs()),
        ("scrub_host", host()),
        ("scrub_addresses", addresses()),
        ("zip_has_no_identity", no_identity()),
        ("settings_drop_host_id", drop_host_id()),
        ("zip_cap_drops_oldest_flight", cap()),
        ("reports_keep_20", keep(&root.join("kept"))),
        ("report_log_tail", log_tail(&root.join("run"))),
        ("crashed_run_forgotten_in_play", forgotten()),
        ("issue_form_filled_in", filled_in()),
        ("screenshot_key", screenshot_key()),
        ("camera_pose_round_trip", camera_pose_round_trip()),
        (
            "camera_capture_tracks_scene_camera",
            camera_capture_tracks_scene_camera(),
        ),
        (
            "crashed_run_preserves_crumbs_and_previous_log",
            crashed_run_preserves_crumbs_and_previous_log(&root.join("crashed")),
        ),
    ];
    let _ = std::fs::remove_dir_all(&root);
    checks
}

fn filled_in() -> Result<String, String> {
    let [(home, user), ..] = homes();
    let me = Identity {
        home: home.clone(),
        user,
        host: "box".into(),
        persona: String::new(),
    };
    let note = format!("Sword shows as a pistol & more\nsaved in {home}/saves");
    let url = issue_url(&note, "0.1.0 (abc)", &me);
    let wanted = [
        "template=bug.md",
        "&title=Sword%20shows%20as%20a%20pistol%20%26%20more&",
        "%2A%2Akjk%20version%3A%2A%2A%200.1.0%20%28abc%29",
        "%3E%20%5B%21WARNING%5D",
        "NO%20ZIP%20YET",
        "-%20%5B%20%5D%20I%20dragged%20and%20dropped%20the%20report%20zip",
    ];
    let long = issue_url(&"é".repeat(9000), "v", &me);
    let empty = issue_url("", "v", &me);
    check(
        wanted.iter().all(|part| url.contains(part))
            && url.contains("&body=")
            && url.contains("Sword%20shows")
            && !url.contains("%C3%85sa")
            && long.len() < 8000
            && empty.contains("&body=")
            && !empty.contains("title="),
        format!("{url} ({} bytes for a long note)", long.len()),
    )
}

fn scrubs() -> Result<String, String> {
    let wrong: Vec<String> = homes()
        .iter()
        .flat_map(|(home, user)| {
            let lower = home.to_lowercase().replace('\\', "/");
            [
                (
                    format!("{home}{}kjk{}saves", SEP[0], SEP[0]),
                    format!("~{}kjk{}saves", SEP[0], SEP[0]),
                ),
                (format!("{lower}/x"), "~/x".to_string()),
                (format!("{user} was here"), "<user> was here".to_string()),
            ]
            .map(|(text, wanted)| (scrub(&text, home, user, "box-7"), wanted))
        })
        .filter(|(got, wanted)| got != wanted)
        .map(|(got, wanted)| format!("{got:?} != {wanted:?}"))
        .collect();
    check(wrong.is_empty(), format!("{wrong:?}"))
}

/// The two ways a path's separator is written, Windows' first.
const SEP: [char; 2] = ['\\', '/'];

fn host() -> Result<String, String> {
    let got = scrub("user zoë on box-7", "/nowhere", "zoë", "box-7");
    check(got == "user <user> on <host>", got)
}

/// Peers' addresses and Steam IDs as a co-op log writes them go; times,
/// versions, loopback and numbers that only look alike stay.
fn addresses() -> Result<String, String> {
    let steam = "76561198000000042";
    let cases = [
        (
            "refused Addr(203.0.113.7:7777): full",
            "refused Addr(<ip>:7777): full",
        ),
        (
            "Joined { peer: Addr([2001:db8::1]:7777) }",
            "Joined { peer: Addr([<ip>]:7777) }",
        ),
        (
            "from fe80::1%3 and ::ffff:198.51.100.2.",
            "from <ip>%3 and <ip>.",
        ),
        (&format!("id={steam}"), "id=<steam id>"),
        (
            &format!("address: \"steam:{steam}\""),
            "address: \"steam:<steam id>\"",
        ),
        (&format!("Steam({steam})"), "Steam(<steam id>)"),
        (
            "at 12:34:56.789 tick 76561198",
            "at 12:34:56.789 tick 76561198",
        ),
        (
            "kjk 0.2.0 (abc1234) on 127.0.0.1:7777 and [::1]:9",
            "kjk 0.2.0 (abc1234) on 127.0.0.1:7777 and [::1]:9",
        ),
        ("bound 0.0.0.0:7777", "bound 0.0.0.0:7777"),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .map(|(text, wanted)| (scrub(text, "", "", ""), *wanted))
        .filter(|(got, wanted)| got != wanted)
        .map(|(got, wanted)| format!("{got:?} != {wanted:?}"))
        .collect();
    check(wrong.is_empty(), format!("{wrong:?}"))
}

fn part(name: &str, text: &str) -> Part {
    Part {
        name: name.into(),
        bytes: text.as_bytes().to_vec(),
        text: true,
    }
}

/// Whether `zip`'s files hold `needle` anywhere, compressed or not.
fn holds(zip: &[u8], needle: &str) -> Result<bool, String> {
    let mut archive =
        ::zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|error| error.to_string())?;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes).map_err(|error| error.to_string())?;
        if bytes
            .windows(needle.len())
            .any(|window| window == needle.as_bytes())
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn no_identity() -> Result<String, String> {
    let (home, user) = homes()[1].clone();
    let me = Identity {
        home: home.clone(),
        user: user.clone(),
        host: "box-7".into(),
        persona: "Revan Fan".into(),
    };
    let parts = vec![
        part(
            "kjk.log",
            &format!("run folder: {home}/.config/kjk/logs on box-7 for {user}"),
        ),
        part(
            "net.log",
            "Join { address: \"203.0.113.7:7777\", name: \"Revan Fan\" } steam id=76561198000000042",
        ),
        part("settings.json", &format!("{{\"saves\":\"{home}/saves\"}}")),
    ];
    let (zipped, _) = zip(parts, &me, LIMIT);
    let found: Vec<&str> = [
        home.as_str(),
        user.as_str(),
        "box-7",
        "Revan Fan",
        "203.0.113.7",
        "76561198000000042",
    ]
    .into_iter()
    .filter(|needle| holds(&zipped, needle).unwrap_or(true))
    .collect();
    check(found.is_empty(), format!("found {found:?}"))
}

/// A report's settings keep neither the host id nor the secret player id.
fn drop_host_id() -> Result<String, String> {
    let kept = settings_text(
        r#"{"host.id":"0011223344556677","player.id":"8899aabbccddeeff","sound.music":"0.5"}"#,
    );
    let gone = [
        "host.id",
        "0011223344556677",
        "player.id",
        "8899aabbccddeeff",
    ];
    check(
        gone.iter().all(|text| !kept.contains(text)) && kept.contains("sound.music"),
        kept,
    )
}

fn cap() -> Result<String, String> {
    // 10 MiB that do not deflate (xorshift).
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let ten: Vec<u8> = (0..10 * 1024 * 1024)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect();
    let flight = |n: u32| Part {
        name: format!("flight-{n}.kjkf"),
        bytes: ten.clone(),
        text: false,
    };
    let me = Identity::default();
    let (zipped, dropped) = zip(
        vec![part("note.txt", "hi"), flight(1), flight(2), flight(3)],
        &me,
        25 * 1024 * 1024,
    );
    check(
        dropped == ["flight-1.kjkf"] && zipped.len() <= 25 * 1024 * 1024,
        format!("dropped {dropped:?}, {} bytes", zipped.len()),
    )
}

fn keep(root: &Path) -> Result<String, String> {
    std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
    let notes = root.join("kjk-report-notes.zip");
    std::fs::write(&notes, b"notes").map_err(|error| error.to_string())?;
    for n in 0..23 {
        let report = format!("report {n}");
        let path = save(root, report.as_bytes()).map_err(|error| error.to_string())?;
        if !path.is_absolute()
            || std::fs::read(path).map_err(|error| error.to_string())? != report.as_bytes()
        {
            return Err(format!("the report just saved did not contain {report}"));
        }
    }
    let count = std::fs::read_dir(root).map_or(0, |entries| entries.count());
    check(
        count == KEPT + 1 && notes.is_file(),
        format!("{count} files including notes"),
    )
}

/// A run's log over `LOG_KEPT` goes in as its last whole lines.
fn log_tail(run: &Path) -> Result<String, String> {
    std::fs::create_dir_all(run).map_err(|error| error.to_string())?;
    let log: String = (0..200_000)
        .map(|n| format!("log line {n:06} of a long run\n"))
        .collect();
    std::fs::write(run.join("kjk.log"), &log).map_err(|error| error.to_string())?;
    let parts = gather_for_run(run, Some(run), false, "", None, None);
    let text = parts
        .iter()
        .find(|part| part.name == "kjk.log")
        .map(|part| String::from_utf8_lossy(&part.bytes).into_owned())
        .unwrap_or_else(String::new);
    check(
        log.len() > LOG_KEPT
            && text.len() <= LOG_KEPT
            && text.starts_with("log line ")
            && text.ends_with("log line 199999 of a long run\n"),
        format!("{} of {} bytes kept", text.len(), log.len()),
    )
}

/// A crashed run is reported from the main menu, not once a game is on.
fn forgotten() -> Result<String, String> {
    let mut world = World::new();
    world.insert_resource(CrashedRun(PathBuf::from("crashed")));
    game_started(&mut world);
    check(
        !world.contains_resource::<CrashedRun>(),
        "a game's start forgets the crashed run".into(),
    )
}

/// The screenshot key: Print Screen by default, kept while a screen or a
/// conversation has the keys, and taken on a release with no press (all
/// Windows sends for Print Screen) but only once for a press and its release.
fn screenshot_key() -> Result<String, String> {
    use crate::pad::{Taken, bit, open_keys};
    use crate::settings::{Binding, Input, KeyMap, Mods};
    use bevy::input::ButtonState::{Pressed, Released};
    let map = KeyMap::default();
    let print = map.binding(Action::Screenshot);
    let ctrl_f11 = Binding::named("Ctrl+F11");
    let kept = [Taken::Screens, Taken::Talk].map(|taken| {
        open_keys(taken, &map).is_some_and(|open| open & bit(Action::Screenshot) != 0)
    });
    // Each case: the binding, the action read as pressed, the keys typed in
    // each frame, and whether each frame asks for a picture.
    let cases = [
        (
            "a release alone (Windows)",
            print,
            false,
            vec![vec![(KeyCode::PrintScreen, Released)]],
            vec![true],
        ),
        (
            "a press, then its release",
            print,
            true,
            vec![
                vec![(KeyCode::PrintScreen, Pressed)],
                vec![(KeyCode::PrintScreen, Released)],
            ],
            vec![true, false],
        ),
        (
            "another key's release",
            print,
            false,
            vec![vec![(KeyCode::F11, Released)]],
            vec![false],
        ),
        (
            "Ctrl+F11 released without Ctrl",
            ctrl_f11,
            false,
            vec![vec![(KeyCode::F11, Released)]],
            vec![false],
        ),
        (
            "no binding",
            None,
            false,
            vec![vec![(KeyCode::PrintScreen, Released)]],
            vec![false],
        ),
    ];
    let wrong: Vec<String> = cases
        .into_iter()
        .filter_map(|(name, binding, pressed, frames, wanted)| {
            let mut down = false;
            let got: Vec<bool> = frames
                .into_iter()
                .enumerate()
                .map(|(frame, typed)| {
                    super::shot_asked(
                        pressed && frame == 0,
                        binding,
                        Mods::default(),
                        typed,
                        &mut down,
                    )
                })
                .collect();
            (got != wanted).then(|| format!("{name}: {got:?}, wanted {wanted:?}"))
        })
        .collect();
    check(
        print.map(|binding| binding.input) == Some(Input::Key(KeyCode::PrintScreen))
            && kept == [true, true]
            && wrong.is_empty(),
        format!("bound to {print:?}; kept over a screen and a conversation {kept:?}; {wrong:?}"),
    )
}

fn camera_pose_round_trip() -> Result<String, String> {
    let cases = [
        ([-12.5, 4.25, 3.8], -150.0_f32, -35.0_f32, 70.0_f32),
        ([55.63, 50.05, 3.90], -45.0, 0.0, 65.0),
        ([48.54, 18.97, 4.03], 35.0, 25.0, 75.0),
        ([0.0, 0.0, 1.8], 135.0, -17.0, 80.0),
    ];
    let mut bad = Vec::new();
    for (position, yaw, pitch, fov) in cases {
        let pose = console::CameraPose {
            position,
            yaw,
            pitch,
            fov: Some(fov),
        };
        let xf = crate::scene::camera_transform(&pose);
        let back = crate::walk::pose(&xf);
        let line = camera_line(
            &xf,
            &Projection::Perspective(PerspectiveProjection {
                fov: fov.to_radians(),
                ..default()
            }),
        );
        let expected_line = format!(
            "camera {:.2} {:.2} {:.2} {yaw:.1} {pitch:.1} {fov:.0}\n",
            position[0], position[1], position[2]
        );
        let ok = (0..3).all(|i| (back.position[i] - position[i]).abs() < 1e-3)
            && (back.yaw - yaw).abs() < 0.05
            && (back.pitch - pitch).abs() < 0.05
            && line == expected_line;
        if !ok {
            bad.push(format!(
                "got {back:?} line={line:?}, expected {expected_line:?}"
            ));
        }
    }
    check(bad.is_empty(), format!("{bad:?}"))
}

fn camera_capture_tracks_scene_camera() -> Result<String, String> {
    use bevy::input::mouse::AccumulatedMouseMotion;
    let mut app = App::new();
    app.init_resource::<Time>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<AccumulatedMouseMotion>()
        .add_systems(Update, crate::scene::fly);

    let first = console::CameraPose {
        position: [55.63, 50.05, 3.90],
        yaw: 61.0,
        pitch: -17.0,
        fov: Some(70.0),
    };
    let second = console::CameraPose {
        position: [48.54, 18.97, 4.03],
        yaw: -90.0,
        pitch: 12.0,
        fov: Some(70.0),
    };
    let cam = app
        .world_mut()
        .spawn((
            Camera3d::default(),
            crate::scene::camera_transform(&first),
            Projection::Perspective(PerspectiveProjection {
                fov: 70.0_f32.to_radians(),
                ..default()
            }),
            crate::scene::FlyCamera {
                yaw: -118.8,
                pitch: -17.0,
            },
        ))
        .id();

    // Stepping `fly` with no input leaves the placed `SceneCamera` untouched
    // rather than overwriting it with stale `FlyCamera` angles.
    app.update();
    let capture = |world: &mut World| -> Option<String> {
        let mut q =
            world.query_filtered::<(&Transform, &Projection), crate::lifecycle_view::SceneCamera>();
        let (xf, proj) = q.iter(world).next()?;
        Some(camera_line(xf, proj))
    };
    let cap1 = capture(app.world_mut());

    // Place a second camera orientation (simulating play updating the camera).
    *app.world_mut().get_mut::<Transform>(cam).expect("cam") =
        crate::scene::camera_transform(&second);
    app.update();
    let cap2 = capture(app.world_mut());

    let ok = cap1.as_deref() == Some("camera 55.63 50.05 3.90 61.0 -17.0 70\n")
        && cap2.as_deref() == Some("camera 48.54 18.97 4.03 -90.0 12.0 70\n")
        && cap1 != cap2;
    check(ok, format!("cap1={cap1:?} cap2={cap2:?}"))
}

/// Issue #921: reporting a `CrashedRun` reads that run's persisted
/// `breadcrumbs.txt` (instead of the fresh menu's `tick 0`), falls back to the
/// current run's F12 screenshot, and attaches the earlier un-ended gameplay
/// run's log/breadcrumbs/hang report when the crashed run itself was a killed
/// restart with no flight segments.
fn crashed_run_preserves_crumbs_and_previous_log(runs: &Path) -> Result<String, String> {
    let run1 = runs.join("20261207-100000-100");
    let run2 = runs.join("20261207-100500-200");
    let run3 = runs.join("20261207-101000-300");
    for dir in [&run1, &run2, &run3] {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    crate::crash::mark(&run1, crate::crash::PLAYER);
    std::fs::write(run1.join("kjk.log"), b"run1 korr_m39aa terentatek\n")
        .map_err(|e| e.to_string())?;
    std::fs::write(
        run1.join(crate::crash::BREADCRUMBS),
        b"tick 12345\nmodule korr_m39aa (Tomb of Naga Sadow)\n",
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(
        run1.join(crate::crash::HANG),
        b"main thread stalled for 18.0 s\n",
    )
    .map_err(|e| e.to_string())?;

    crate::crash::mark(&run2, crate::crash::PLAYER);
    std::fs::write(run2.join("kjk.log"), b"run2 killed restart\n").map_err(|e| e.to_string())?;
    std::fs::write(
        run2.join(crate::crash::BREADCRUMBS),
        b"tick 7\nmodule menu\n",
    )
    .map_err(|e| e.to_string())?;

    std::fs::write(run3.join(SHOT), b"PNG-CURRENT").map_err(|e| e.to_string())?;

    let parts = gather_for_run(&run2, Some(&run3), true, "froze", None, None);
    let find = |name: &str| {
        parts
            .iter()
            .find(|p| p.name == name)
            .map(|p| String::from_utf8_lossy(&p.bytes).into_owned())
    };
    let crumbs = find("breadcrumbs.txt");
    let shot = find("screenshot.png");
    let prev_log = find("previous-kjk.log");
    let prev_crumbs = find("previous-breadcrumbs.txt");
    let prev_hang = find("previous-hang.txt");
    let ok = crumbs.as_deref() == Some("tick 7\nmodule menu\n")
        && shot.as_deref() == Some("PNG-CURRENT")
        && prev_log.as_deref() == Some("run1 korr_m39aa terentatek\n")
        && prev_crumbs
            .as_deref()
            .is_some_and(|s| s.contains("korr_m39aa"))
        && prev_hang.as_deref().is_some_and(|s| s.contains("18.0 s"));
    check(
        ok,
        format!(
            "crumbs={crumbs:?} shot={shot:?} prev_log={prev_log:?} prev_crumbs={prev_crumbs:?} prev_hang={prev_hang:?}"
        ),
    )
}
