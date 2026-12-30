//! The screenshot key (`Action::Screenshot`) saves a picture of the window
//! in the user's folder's `screenshots` (`shoot`).
//!
//! Bug reports: F12 (`Action::Report`) takes a screenshot and asks what
//! went wrong (`ui::screens::report`); the report is a zip in the user's
//! folder's `reports` holding the note, the screenshot, the machine, the
//! run's manifest, log, crash and flight recorder, the world now, the
//! settings, the breadcrumbs, where the camera was, and how fast the frames
//! were when F12 was pressed (`report_perf`). Every text in it is
//! scrubbed of the home folder, the user's name and the machine's; `host.id` is left out, and
//! none of the games' files go in. Nothing is sent by itself: the folder (the
//! zip selected) and GitHub's new-issue page are opened for the player to drag
//! it on, the issue's one box filled in with the note (scrubbed) and the
//! version, for the player to read before submitting. GitHub takes no file in
//! a new-issue address, so the zip can only be dropped by the player; the box
//! is a plain markdown one (`.github/ISSUE_TEMPLATE/bug.md`) because an issue
//! form's fields take a dropped file as its name only.

use std::io::Write;
use std::path::{Path, PathBuf};

use bevy::prelude::*;
use ui::intent::Intent;

use crate::settings::Action;
use crate::ui_view::{Ui, UiIntents};

/// Where a new issue is opened: the bug template (`issue_url` fills it in).
const ISSUE: &str = "https://github.com/kjk-engine/kjk/issues/new?template=bug.md";
/// How long an issue's title may be, from the note's first line.
const TITLE_KEPT: usize = 80;
/// How much of the note goes in the address: browsers and GitHub refuse long ones.
const NOTE_KEPT: usize = 1000;
/// How big a report may be: GitHub's attachment limit.
const LIMIT: usize = 25 * 1024 * 1024;
/// How many reports are kept.
const KEPT: usize = 20;
/// How much of the run's log (or manifest, or crash) a report keeps: its end.
const LOG_KEPT: usize = 4 * 1024 * 1024;
/// The screenshot F12 took, in the run's folder.
const SHOT: &str = "report.png";

/// A file of the report.
pub struct Part {
    pub name: String,
    pub bytes: Vec<u8>,
    /// Text is scrubbed (`scrub`); the rest goes as it is.
    pub text: bool,
}

/// Function building an extra text attachment `(file_name, bytes)` for an F12
/// bug report.
pub type ReportPartGather = fn(&World) -> Option<(&'static str, Vec<u8>)>;

/// Extra text files registered by client HUD plugins for F12 bug reports.
#[derive(Resource, Default)]
pub(crate) struct ExtraReportParts(pub(crate) Vec<ReportPartGather>);

/// Registers a bug-report attachment builder on `app`.
pub fn register_report_part(app: &mut App, gather: ReportPartGather) {
    app.init_resource::<ExtraReportParts>();
    app.world_mut()
        .resource_mut::<ExtraReportParts>()
        .0
        .push(gather);
}

/// What names this machine's player: scrubbed from every text.
#[derive(Default, Clone)]
pub struct Identity {
    pub home: String,
    pub user: String,
    pub host: String,
    /// The player's Steam name, where Steam is open.
    pub persona: String,
}

impl Identity {
    pub fn here() -> Identity {
        let var = |names: [&str; 2]| {
            names
                .iter()
                .find_map(|name| std::env::var(name).ok())
                .unwrap_or_else(String::new)
        };
        Identity {
            home: var(["HOME", "USERPROFILE"]),
            user: var(["USER", "USERNAME"]),
            host: sysinfo::System::host_name().unwrap_or_else(String::new),
            persona: persona().unwrap_or_else(String::new),
        }
    }

    /// `text` with all of this identity scrubbed (`scrub`), the Steam name
    /// as `<player>` too.
    pub fn scrub(&self, text: &str) -> String {
        let out = scrub(text, &self.home, &self.user, &self.host);
        replace_any_case(&out, &self.persona, "<player>")
    }
}

/// The player's Steam name, where Steam is built in and open.
#[cfg(feature = "steam")]
fn persona() -> Option<String> {
    net::io::steam::persona_name()
}

#[cfg(not(feature = "steam"))]
fn persona() -> Option<String> {
    None
}

/// `text` with `from` put as `to`, whatever its case.
fn replace_any_case(text: &str, from: &str, to: &str) -> String {
    if from.is_empty() {
        return text.to_string();
    }
    let (lower, from) = (text.to_lowercase(), from.to_lowercase());
    // Byte places carry over only while lowering kept every length.
    if lower.len() != text.len() {
        return text.replace(&from, to);
    }
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for (at, _) in lower.match_indices(&from) {
        out.push_str(&text[last..at]);
        out.push_str(to);
        last = at + from.len();
    }
    out.push_str(&text[last..]);
    out
}

/// `text` with the home folder (either way its separators go, any case)
/// as `~`, then the user's name as `<user>` and the machine's as `<host>`;
/// IP addresses and Steam IDs too (`scrub_addresses`).
pub fn scrub(text: &str, home: &str, user: &str, host: &str) -> String {
    let mut out = scrub_addresses(text);
    if !home.is_empty() {
        for home in [
            home.to_string(),
            home.replace('\\', "/"),
            home.replace('/', "\\"),
        ] {
            out = replace_any_case(&out, &home, "~");
        }
    }
    out = replace_any_case(&out, user, "<user>");
    replace_any_case(&out, host, "<host>")
}

/// `text` with every IP address as `<ip>` (but loopback's and the
/// unspecified one, which name nobody) and every Steam ID as `<steam id>`:
/// a co-op log names its peers by these, and Steam's start the player.
fn scrub_addresses(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    for c in text.chars() {
        if c.is_ascii_hexdigit() || c == ':' || c == '.' {
            run.push(c);
        } else {
            out.push_str(&scrub_run(&run));
            run.clear();
            out.push(c);
        }
    }
    out.push_str(&scrub_run(&run));
    out
}

/// A run of hex digits, colons and dots with the addresses in it scrubbed:
/// all of it an IPv6 address, or pieces between its colons (an IPv4
/// address and its port, a Steam ID after `steam:`).
fn scrub_run(run: &str) -> String {
    let named = |core: &str| {
        core.parse::<std::net::IpAddr>()
            .ok()
            .filter(|ip| !ip.is_loopback() && !ip.is_unspecified())
            .is_some()
    };
    let ends = |c: char| c == '.' || c == ':';
    let core = run.trim_start_matches('.').trim_end_matches(ends);
    if core.contains(':') && named(core) {
        return run.replacen(core, "<ip>", 1);
    }
    run.split(':')
        .map(|piece| {
            let core = piece.trim_matches('.');
            if named(core) {
                piece.replacen(core, "<ip>", 1)
            } else if core.len() == 17
                && core.starts_with("7656119")
                && core.bytes().all(|b| b.is_ascii_digit())
            {
                piece.replacen(core, "<steam id>", 1)
            } else {
                piece.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(":")
}

/// The settings' file without this install's host id (which would tie
/// every report from one machine together) and without its secret player
/// id (which nobody but the hosts it joins may see).
pub fn settings_text(json: &str) -> String {
    let mut values: std::collections::BTreeMap<String, String> =
        serde_json::from_str(json).unwrap_or_else(|_| std::collections::BTreeMap::new());
    values.remove(crate::settings::HOST_ID);
    values.remove(crate::settings::PLAYER_ID);
    serde_json::to_string_pretty(&values).expect("strings serialize")
}

/// The zip of `parts`, their texts scrubbed of `me`; over `limit`, the
/// oldest flight recorder segments dropped until it fits. The zip, and the
/// parts dropped.
pub fn zip(mut parts: Vec<Part>, me: &Identity, limit: usize) -> (Vec<u8>, Vec<String>) {
    for part in parts.iter_mut().filter(|part| part.text) {
        let text = String::from_utf8_lossy(&part.bytes);
        part.bytes = me.scrub(&text).into_bytes();
    }
    let mut dropped = Vec::new();
    loop {
        let zipped = packed(&parts, &dropped);
        let oldest = parts
            .iter()
            .enumerate()
            .filter_map(|(at, part)| Some((segment(&part.name)?, at)))
            .min();
        match oldest {
            Some((_, at)) if zipped.len() > limit => dropped.push(parts.remove(at).name),
            _ => return (zipped, dropped),
        }
    }
}

/// A flight recorder segment's number (`flight-3.kjkf`).
pub fn segment(name: &str) -> Option<u32> {
    name.strip_prefix("flight-")?
        .strip_suffix(".kjkf")?
        .parse()
        .ok()
}

/// `parts` deflated into a zip, with a note of those `dropped`.
fn packed(parts: &[Part], dropped: &[String]) -> Vec<u8> {
    let mut zip = ::zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = ::zip::write::SimpleFileOptions::default()
        .compression_method(::zip::CompressionMethod::Deflated);
    let note = (!dropped.is_empty()).then(|| Part {
        name: "dropped.txt".into(),
        bytes: format!("left out to fit {LIMIT} bytes: {}\n", dropped.join(", ")).into_bytes(),
        text: true,
    });
    for part in parts.iter().chain(note.as_ref()) {
        let written = zip
            .start_file(part.name.as_str(), options)
            .map_err(std::io::Error::other)
            .and_then(|()| zip.write_all(&part.bytes));
        if let Err(error) = written {
            warn!(target: "report", "{}: {error}", part.name);
        }
    }
    zip.finish()
        .map(std::io::Cursor::into_inner)
        .unwrap_or_else(|error| {
            warn!(target: "report", "the zip: {error}");
            Vec::new()
        })
}

/// A free name in `folder` for a file made now: `<prefix>-<UTC time>.<ext>`,
/// with `-2`, `-3` and so on after the time when that name is taken.
fn stamped(folder: &Path, prefix: &str, ext: &str) -> PathBuf {
    let now = saves::now();
    let (year, month, day) = saves::civil_from_days((now / 86_400) as i64);
    let seconds = now % 86_400;
    let stem = format!(
        "{prefix}-{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    );
    (1..)
        .map(|n| {
            folder.join(if n == 1 {
                format!("{stem}.{ext}")
            } else {
                format!("{stem}-{n}.{ext}")
            })
        })
        .find(|path| !path.exists())
        .expect("a free name")
}

/// `bytes` kept in `reports` as `kjk-report-<UTC time>.zip`, the newest
/// `KEPT` kept; its absolute path, which the desktop uses to select it.
pub fn save(reports: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let reports = std::path::absolute(reports)?;
    std::fs::create_dir_all(&reports)?;
    let path = stamped(&reports, "kjk-report", "zip");
    std::fs::write(&path, bytes)?;
    let mut kept: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(reports)?
        .flatten()
        .filter_map(|entry| {
            let old = entry.path();
            let stem = old.file_stem()?.to_str()?.strip_prefix("kjk-report-")?;
            let (date, rest) = stem.split_once('-')?;
            let (time, suffix) = rest
                .split_once('-')
                .map_or((rest, None), |(t, n)| (t, Some(n)));
            let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
            if old == path
                || old.extension()? != "zip"
                || date.len() != 8
                || time.len() != 6
                || !digits(date)
                || !digits(time)
                || suffix.is_some_and(|n| !digits(n))
                || !entry.file_type().ok()?.is_file()
            {
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, old))
        })
        .collect();
    kept.sort();
    for (_, old) in &kept[..kept.len().saturating_sub(KEPT - 1)] {
        let _ = std::fs::remove_file(old);
    }
    Ok(path)
}

/// The machine: the build, OS and CPU, memory, and the window.
fn system_text(settings: Option<&crate::settings::Settings>) -> String {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    system.refresh_cpu_all();
    let cpu = system
        .cpus()
        .first()
        .map_or_else(String::new, |cpu| cpu.brand().to_string());
    let setting = |key: &str| {
        settings
            .and_then(|settings| settings.value(key))
            .unwrap_or("")
            .to_string()
    };
    format!(
        "{}os version {}\ncpu {cpu} ({} cores)\nmemory {} MiB\nwindow {} {}\n",
        crate::crash::facts(),
        sysinfo::System::long_os_version().unwrap_or_else(String::new),
        system.cpus().len(),
        system.total_memory() / (1024 * 1024),
        setting("display.mode"),
        setting("display.size"),
    )
}

/// What `run`'s flight recorder segments are of: each one's level and the
/// digest of its data (another edition or a mod differs).
fn data_text(segments: &[Part]) -> String {
    segments
        .iter()
        .filter_map(|part| {
            let recording = sim::flight::read(&part.bytes).ok()?;
            let digest: String = recording
                .level
                .digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            Some(format!("{} {} {digest}\n", part.name, recording.level.name))
        })
        .collect()
}

/// `bytes`' last whole lines within `most` bytes (all of them when they fit).
fn tail(bytes: Vec<u8>, most: usize) -> Vec<u8> {
    if bytes.len() <= most {
        return bytes;
    }
    let cut = bytes.len() - most;
    let start = bytes[cut..]
        .iter()
        .position(|byte| *byte == b'\n')
        .map_or(bytes.len(), |at| cut + at + 1);
    bytes[start..].to_vec()
}

/// Gathers report parts for `run`. When `is_crashed` is true (`CrashedRun`):
/// - `breadcrumbs.txt` is read from `run` on disk rather than the fresh main
///   menu run's in-memory `CRUMBS` (`tick 0`).
/// - `screenshot.png` falls back to `current_run` where F12 saved it.
/// - If `run` itself has no `crash.txt` and no flight segments (e.g. a killed
///   restart after an earlier freeze), the most recent earlier un-ended player
///   run's `kjk.log`, `breadcrumbs.txt`, `hang.txt`, and `crash.txt` are also
///   attached with a `previous-` prefix.
///
/// When `earlier` names a run that crashed before this one (`EarlierCrash`),
/// that run's same four files are attached with the `previous-` prefix.
pub fn gather_for_run(
    run: &Path,
    current_run: Option<&Path>,
    is_crashed: bool,
    earlier: Option<&Path>,
    note: &str,
    now: Option<Vec<u8>>,
    settings: Option<&crate::settings::Settings>,
) -> Vec<Part> {
    let text = |name: &str, bytes: Vec<u8>| Part {
        name: name.into(),
        bytes,
        text: true,
    };
    let mut parts = vec![
        text("note.txt", note.as_bytes().to_vec()),
        text("system.txt", system_text(settings).into_bytes()),
    ];
    for name in [
        "manifest.json",
        "kjk.log",
        crate::crash::CRASH,
        crate::crash::HANG,
    ] {
        if let Ok(bytes) = std::fs::read(run.join(name)) {
            parts.push(text(name, tail(bytes, LOG_KEPT)));
        }
    }
    let mut mismatches: Vec<(String, Vec<u8>)> = std::fs::read_dir(run)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_str()?.to_string();
            if !(name.starts_with("coop-mismatch-") && name.ends_with(".txt")) {
                return None;
            }
            let bytes = std::fs::read(entry.path()).ok()?;
            Some((name, tail(bytes, LOG_KEPT)))
        })
        .collect();
    mismatches.sort_by(|(a, _), (b, _)| a.cmp(b));
    for (name, bytes) in mismatches {
        parts.push(text(&name, bytes));
    }
    let mut segments: Vec<Part> = std::fs::read_dir(run)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter_map(|path| {
            let name = path.file_name()?.to_str()?.to_string();
            segment(&name)?;
            Some(Part {
                bytes: std::fs::read(&path).ok()?,
                name,
                text: false,
            })
        })
        .collect();
    segments.sort_by_key(|part| segment(&part.name));
    let has_segments = !segments.is_empty();
    parts.push(text("data.txt", data_text(&segments).into_bytes()));
    parts.extend(segments);
    let shot = std::fs::read(run.join(SHOT)).ok().or_else(|| {
        is_crashed
            .then_some(current_run)
            .flatten()
            .filter(|cur| *cur != run)
            .and_then(|cur| std::fs::read(cur.join(SHOT)).ok())
    });
    if let Some(shot) = shot {
        parts.push(Part {
            name: "screenshot.png".into(),
            bytes: shot,
            text: false,
        });
    }
    if let Some(now) = now {
        parts.push(Part {
            name: "now.kjkv".into(),
            bytes: now,
            text: false,
        });
    }
    if let Some(json) = settings
        .and_then(|settings| settings.path())
        .and_then(|path| std::fs::read_to_string(path).ok())
    {
        parts.push(text("settings.json", settings_text(&json).into_bytes()));
    }
    let crumbs = if is_crashed {
        std::fs::read_to_string(run.join(crate::crash::BREADCRUMBS))
            .unwrap_or_else(|_| "(no persisted breadcrumbs from crashed run)\n".into())
    } else {
        crate::crash::crumbs()
            .map(|crumbs| crumbs.to_string())
            .or_else(|| std::fs::read_to_string(run.join(crate::crash::BREADCRUMBS)).ok())
            .unwrap_or_else(String::new)
    };
    parts.push(text("breadcrumbs.txt", crumbs.into_bytes()));
    let earlier = earlier.map(Path::to_path_buf).or_else(|| {
        let killed = is_crashed && !has_segments && !run.join(crate::crash::CRASH).exists();
        run.parent()
            .filter(|_| killed)
            .and_then(|runs| crate::crash::earlier_unexpected_end(runs, run))
    });
    if let Some(earlier) = earlier {
        for (src, dst) in [
            ("kjk.log", "previous-kjk.log"),
            (crate::crash::BREADCRUMBS, "previous-breadcrumbs.txt"),
            (crate::crash::HANG, "previous-hang.txt"),
            (crate::crash::CRASH, "previous-crash.txt"),
        ] {
            if let Ok(bytes) = std::fs::read(earlier.join(src)) {
                parts.push(text(dst, tail(bytes, LOG_KEPT)));
            }
        }
    }
    parts
}

/// A game started: a report now is of it, not of a run that crashed
/// before. The run that crashed is kept as `EarlierCrash`, so the next
/// report still contains its crash.
pub fn game_started(world: &mut World) {
    if let Some(CrashedRun(crashed)) = world.remove_resource::<CrashedRun>() {
        world.insert_resource(EarlierCrash(crashed));
    }
}

/// The run a report is of when it is not this one: the one that crashed
/// (`crash::notice`), until a report of it is made.
#[derive(Resource)]
pub struct CrashedRun(pub PathBuf);

/// The run that crashed before this one, when the player started a game
/// instead of reporting it from the main menu. The next report of this run
/// also contains that run's crash, hang report, breadcrumbs and log, each
/// with the `previous-` prefix (`gather_for_run`). A player who crashed
/// often loads the save again and presses F12 there. Without this, that
/// report would contain no crash at all.
#[derive(Resource)]
pub struct EarlierCrash(pub PathBuf);

pub struct ReportPlugin;

impl Plugin for ReportPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Shots>()
            .init_resource::<ScriptedReport>()
            .add_systems(
                Update,
                (ask, make, shoot, tell)
                    .chain()
                    .after(crate::ui_view::Stepped)
                    .before(crate::photo_mode::PhotoKeys)
                    .run_if(resource_exists::<Ui>),
            );
    }
}

/// Clears any in-flight F12 bug-report capture state when returning to menu.
pub(crate) fn uninstall(world: &mut World) {
    world.remove_resource::<ShotCamera>();
    world.remove_resource::<ShotPerformance>();
    if let Some(mut r) = world.get_resource_mut::<ScriptedReport>() {
        r.0 = false;
    }
}

/// Where the camera was when F12 was pressed, as the console's `camera`
/// command that puts it back there (`camera_line`).
#[derive(Resource)]
struct ShotCamera(String);

/// `performance.txt` as it was when F12 was pressed (`report_perf`).
#[derive(Resource)]
struct ShotPerformance(String);

/// A script asked for a report as F12 does (the console's `ui report`).
#[derive(Resource, Default)]
pub struct ScriptedReport(pub bool);

/// The scene camera's place as the console's `camera` command takes it:
/// position in metres, yaw and pitch in degrees, then the vertical field of
/// view in degrees.
fn camera_line(transform: &Transform, projection: &Projection) -> String {
    let pose = crate::walk::pose(transform);
    let ([x, y, z], yaw, pitch) = (pose.position, pose.yaw, pose.pitch);
    let fov = match projection {
        Projection::Perspective(perspective) => perspective.fov.to_degrees(),
        _ => crate::viewer::DEFAULT_VIEW_ANGLE,
    };
    format!("camera {x:.2} {y:.2} {z:.2} {yaw:.1} {pitch:.1} {fov:.0}\n")
}

/// How many frames after F12 the report box opens. The screenshot is of the
/// frame drawn after the press, and opening the box in that frame took the
/// target block and the target's name out of it.
const BOX_AFTER_FRAMES: u8 = 2;

/// F12, or a script's `ui report`: the frame as it is into the run's folder,
/// then the box, a few frames later (`BOX_AFTER_FRAMES`), so the picture
/// shows the game as the player saw it. It keeps where the camera is and how
/// fast the frames were too.
fn ask(
    mut commands: Commands,
    mut ui: ResMut<Ui>,
    (actions, mut scripted): (Option<Res<crate::pad::Actions>>, ResMut<ScriptedReport>),
    folder: Res<console::RunFolder>,
    windows: Query<(), With<bevy::window::PrimaryWindow>>,
    mut waiting: Local<Option<u8>>,
    cameras: Query<(&Transform, &Projection), crate::lifecycle_view::SceneCamera>,
) {
    if let Some(frames) = *waiting {
        *waiting = frames.checked_sub(1);
        if waiting.is_none() {
            let ui = &mut *ui;
            ui.stack.open("report", &ui.vm);
        }
        return;
    }
    let pressed = actions.is_some_and(|actions| actions.pressed(Action::Report));
    if !(std::mem::take(&mut scripted.0) || pressed) || ui.stack.has("report") {
        return;
    }
    if let Some((transform, projection)) = cameras.iter().next() {
        commands.insert_resource(ShotCamera(camera_line(transform, projection)));
    }
    // The frames before the report box opens. The box is a screen, and while
    // a screen is open the pacer lets the game draw at most 60 frames a second.
    commands.queue(|world: &mut World| {
        let facts = crate::report_perf::gather(world, true);
        world.insert_resource(ShotPerformance(crate::report_perf::text(&facts)));
    });
    if !windows.is_empty() {
        let path = folder.0.join(SHOT);
        commands
            .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
            .observe(bevy::render::view::screenshot::save_to_disk(path));
    }
    *waiting = Some(BOX_AFTER_FRAMES);
}

/// The folder the screenshot key saves in: the user's folder's
/// `screenshots`.
fn screenshots() -> PathBuf {
    crate::settings::folder().map_or_else(
        || crate::run_files::artifacts().join("screenshots"),
        |folder| folder.join("screenshots"),
    )
}

/// The screenshots saved and not yet told (`tell`). The capture's observer
/// fills it a frame or more after the key.
#[derive(Resource, Default, Clone)]
struct Shots(std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>>);

/// Whether the screenshot key asks for a picture this frame. The action
/// pressed asks. So does a release of its key that came with no press
/// (`down` remembers a press), with the binding's modifiers held. Windows
/// sends only the release of Print Screen, so that key never reads as
/// pressed there.
fn shot_asked(
    pressed: bool,
    binding: Option<crate::settings::Binding>,
    mods: crate::settings::Mods,
    typed: impl IntoIterator<Item = (KeyCode, bevy::input::ButtonState)>,
    down: &mut bool,
) -> bool {
    let key = binding.and_then(|binding| match binding.input {
        crate::settings::Input::Key(key) if mods.covers(binding.mods) => Some(key),
        _ => None,
    });
    let mut lone_release = false;
    for (code, state) in typed {
        if Some(code) != key {
            continue;
        }
        match state {
            bevy::input::ButtonState::Pressed => *down = true,
            bevy::input::ButtonState::Released => {
                lone_release |= !*down;
                *down = false;
            }
        }
    }
    pressed || lone_release
}

/// The screenshot key (`Action::Screenshot`, Print Screen by default): the
/// window as it is now, saved as a PNG in the screenshots folder. The key
/// works in play, in a conversation and over a screen (`pad::SCREEN_KEYS`).
#[allow(clippy::too_many_arguments)]
fn shoot(
    mut commands: Commands,
    actions: Option<Res<crate::pad::Actions>>,
    map: Option<Res<crate::settings::KeyMap>>,
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut typed: MessageReader<bevy::input::keyboard::KeyboardInput>,
    mut down: Local<bool>,
    shots: Res<Shots>,
    windows: Query<(), With<bevy::window::PrimaryWindow>>,
    mut photo: Option<ResMut<crate::photo_mode::PhotoMode>>,
    (mut added, mut now): (
        Option<ResMut<crate::sound::Added>>,
        Option<ResMut<crate::sound::Now>>,
    ),
    mut shutter: Local<Option<Option<audio::Clip>>>,
) {
    let typed = typed.read().map(|input| (input.key_code, input.state));
    // Photo mode keeps the frame's actions while play has none.
    let actions = photo
        .as_deref()
        .and_then(crate::photo_mode::PhotoMode::keys)
        .copied()
        .or(actions.as_deref().copied());
    let asked = shot_asked(
        actions.is_some_and(|actions| actions.pressed(Action::Screenshot)),
        map.and_then(|map| map.binding(Action::Screenshot)),
        keys.map_or_else(Default::default, |keys| crate::settings::Mods::held(&keys)),
        typed,
        &mut down,
    );
    // Photo mode takes the picture a frame later, its corner line hidden.
    let asked = photo
        .as_deref_mut()
        .map_or(asked, |photo| photo.shoots(asked));
    if !asked || windows.is_empty() {
        return;
    }
    // A picture taken in photo mode sounds a camera's shutter. The clip goes
    // to the bank with each picture, because a new session makes a new bank.
    if photo
        .as_deref()
        .is_some_and(crate::photo_mode::PhotoMode::is_on)
        && let (Some(added), Some(now)) = (added.as_deref_mut(), now.as_deref_mut())
        && let Some(clip) = shutter.get_or_insert_with(crate::photo_mode::shutter)
    {
        added
            .0
            .push((crate::photo_mode::SHUTTER.into(), clip.clone()));
        now.0.push(crate::photo_mode::SHUTTER.into());
    }
    let folder = screenshots();
    if let Err(error) = std::fs::create_dir_all(&folder) {
        warn!(target: "report", folder = %folder.display(), "screenshots folder: {error}");
        return;
    }
    let path = stamped(&folder, "kjk", "png");
    let mut save = bevy::render::view::screenshot::save_to_disk(path.clone());
    let saved = shots.0.clone();
    commands
        .spawn(bevy::render::view::screenshot::Screenshot::primary_window())
        .observe(
            move |captured: On<bevy::render::view::screenshot::ScreenshotCaptured>| {
                save(captured);
                if path.exists() {
                    saved.lock().expect("shots").push(path.clone());
                }
            },
        );
}

/// A screenshot saved: "Screenshot saved" at the window's right edge, and
/// the file's path in the messages.
fn tell(shots: Res<Shots>, mut ui: ResMut<Ui>, mut told: Option<ResMut<crate::progress::Told>>) {
    let saved = std::mem::take(&mut *shots.0.lock().expect("shots"));
    for path in saved {
        ui.vm
            .feedback
            .push(format!("Screenshot saved as {}.", path.display()));
        if let Some(told) = told.as_deref_mut() {
            told.notices.push("Screenshot saved".into());
        }
    }
}

/// The run a report is of and its files, and whether that run is one that
/// crashed (`CrashedRun`). A report of this run takes the world now, and
/// the crash of the run before when one waits (`EarlierCrash`). Each of the
/// two is reported once.
fn gather_report(world: &mut World, note: &str) -> (Vec<Part>, bool) {
    let crashed = world
        .remove_resource::<CrashedRun>()
        .map(|crashed| crashed.0);
    let earlier = match crashed {
        Some(_) => None,
        None => world
            .remove_resource::<EarlierCrash>()
            .map(|earlier| earlier.0),
    };
    let current_run = world.resource::<console::RunFolder>().0.clone();
    let run = crashed.clone().unwrap_or_else(|| current_run.clone());
    // The world now, unless the report is of a run that crashed.
    let now = crashed
        .is_none()
        .then(|| crate::sim_host::current_save(world))
        .flatten();
    let settings = world.get_resource::<crate::settings::Settings>().cloned();
    let parts = gather_for_run(
        &run,
        Some(&current_run),
        crashed.is_some(),
        earlier.as_deref(),
        note,
        now,
        settings.as_ref(),
    );
    (parts, crashed.is_some())
}

/// The box's Make report: the report made and kept, the folder and the
/// new-issue page opened, and a message saying where it is.
fn make(world: &mut World) {
    let Some(note) = take_report(world) else {
        return;
    };
    let (mut parts, crashed) = gather_report(world, &note);
    let me = Identity::here();
    if !crashed
        && !parts.iter().any(|part| part.name == "net.json")
        && let Some(report) = crate::sim_host::live_net_json(world)
        && let Ok(bytes) = serde_json::to_vec_pretty(&report)
    {
        parts.push(Part {
            name: "net.json".to_string(),
            bytes,
            text: true,
        });
    }
    // Where the camera was at F12, else where it is now (a report made
    // without F12, by the console's `ui` commands).
    let camera = world
        .remove_resource::<ShotCamera>()
        .map(|shot| shot.0)
        .or_else(|| {
            let mut cameras = world
                .query_filtered::<(&Transform, &Projection), crate::lifecycle_view::SceneCamera>();
            let (transform, projection) = cameras.iter(world).next()?;
            Some(camera_line(transform, projection))
        });
    if let Some(camera) = camera {
        parts.push(Part {
            name: "camera.txt".into(),
            bytes: camera.into_bytes(),
            text: true,
        });
    }
    // How fast the frames were at F12, else now. A report of a run that
    // crashed has none, since this run's frames are not that run's.
    let performance = world
        .remove_resource::<ShotPerformance>()
        .map(|shot| shot.0);
    if !crashed {
        if let Some(extra) = world.get_resource::<ExtraReportParts>() {
            for gather_part in &extra.0 {
                if let Some((name, bytes)) = gather_part(world) {
                    parts.push(Part {
                        name: name.into(),
                        bytes,
                        text: true,
                    });
                }
            }
        }
        let performance = performance
            .unwrap_or_else(|| crate::report_perf::text(&crate::report_perf::gather(world, false)));
        parts.push(Part {
            name: "performance.txt".into(),
            bytes: performance.into_bytes(),
            text: true,
        });
    }
    // Whether a console command changed the game shown, and the console's
    // log: a report of a state normal play cannot reach says so.
    let cheated = world
        .get_resource::<crate::sim_host::PresentedSnapshot>()
        .map(|presented| presented.0.current().cheats.used);
    if let Some(log) = world.get_resource::<crate::console_view::ConsoleLog>() {
        parts.push(Part {
            name: "console.txt".into(),
            bytes: crate::console_view::report_text(cheated, log).into_bytes(),
            text: true,
        });
    }
    let (zipped, dropped) = zip(parts, &me, LIMIT);
    if !dropped.is_empty() {
        warn!(target: "report", ?dropped, "left out of the report to fit");
    }
    let reports = crate::settings::folder().map_or_else(
        || crate::run_files::artifacts().join("reports"),
        |folder| folder.join("reports"),
    );
    // Only a player's game opens anything on the desktop.
    let player = world
        .get_resource::<crate::crash::PlayerRun>()
        .is_some_and(|player| player.0);
    let told = match save(&reports, &zipped) {
        Ok(path) => {
            info!(target: "report", path = %path.display(), bytes = zipped.len(), "report made");
            if player {
                show_file(&path);
                let stamp = crate::build_stamp();
                let version = format!("{} ({})", stamp.version, stamp.git_sha);
                open_page(&issue_url(&note, &version, &me));
            }
            format!(
                "The report is saved as {}. Drag it onto the issue's box opened in your browser.",
                me.scrub(&path.display().to_string())
            )
        }
        Err(error) => format!("The report could not be saved: {error}"),
    };
    let mut ui = world.resource_mut::<Ui>();
    let ui = &mut *ui;
    ui.stack.close("report");
    ui.vm.session.error = Some(told);
    ui.stack.open("message", &ui.vm);
}

/// The box's note, if its Make report was pressed (the intent taken).
fn take_report(world: &mut World) -> Option<String> {
    let mut intents = world.get_resource_mut::<UiIntents>()?;
    let at = intents
        .0
        .iter()
        .position(|intent| matches!(intent, Intent::Report(_)))?;
    match intents.0.remove(at) {
        Intent::Report(note) => Some(note),
        _ => None,
    }
}

/// `text` as a URL's query value.
fn encoded(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
        out
    })
}

/// The warning at the top of a new bug report. Players often submit without
/// the zip because they think the game attached it. The same text is in
/// `.github/ISSUE_TEMPLATE/bug.md`.
const ZIP_WARNING: &str = "> [!WARNING]\n> **The report zip is NOT attached automatically.** \
You must drag and drop the `kjk-report-….zip` file from the folder the game opened onto this box \
before you press Create. Without the zip we cannot replay the bug.";

/// The line where the zip goes. If the player forgets the zip, this line stays
/// in the issue and shows that it is missing.
const ZIP_DROP_HERE: &str = "⚠️ **NO ZIP YET.** Drag and drop the `kjk-report-….zip` file onto this box, \
then delete this line.";

/// A box the player ticks only after dropping the zip.
const ZIP_CHECKBOX: &str = "- [ ] I dragged and dropped the report zip onto this box";

/// The bug template filled in: the title the note's first line, the box
/// (`body`) the note and the version, the note scrubbed of `me`, with
/// comments saying what else may go in and where the zip is dropped.
pub fn issue_url(note: &str, version: &str, me: &Identity) -> String {
    let note = me.scrub(note.trim());
    let title: String = note
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(TITLE_KEPT)
        .collect();
    let happened: String = note.chars().take(NOTE_KEPT).collect();
    let body = [
        ZIP_WARNING,
        "",
        "<!-- What happened, and what you expected instead. -->",
        &happened,
        "",
        "<!-- Anything else: which game, where your copy is from, mods, how often it happens. -->",
        "",
        "",
        &format!("**kjk version:** {version}"),
        "",
        "**Report:**",
        ZIP_DROP_HERE,
        "",
        ZIP_CHECKBOX,
    ]
    .join("\n");
    let mut url = ISSUE.to_string();
    for (field, value) in [("title", title.as_str()), ("body", body.as_str())] {
        if !value.is_empty() {
            url.push_str(&format!("&{field}={}", encoded(value)));
        }
    }
    url
}

/// The folder holding `file` opened as the system opens one, `file` selected
/// where the system can (Windows' Explorer, macOS' Finder).
fn show_file(file: &Path) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Explorer reads `/select,"path"` as one argument, not as Rust quotes it.
        let mut select = std::ffi::OsString::from("/select,\"");
        select.push(file.as_os_str());
        select.push("\"");
        if let Err(error) = std::process::Command::new("explorer")
            .raw_arg(&select)
            .spawn()
        {
            warn!(target: "report", "explorer {select:?}: {error}");
        }
    }
    #[cfg(target_os = "macos")]
    spawn("open", &["-R".as_ref(), file.as_os_str()]);
    #[cfg(not(any(windows, target_os = "macos")))]
    if let Some(folder) = file.parent() {
        spawn("xdg-open", &[folder.as_os_str()]);
    }
}

/// Opens `folder` in the system's file manager.
pub fn open_folder(folder: &Path) {
    let program = if cfg!(windows) {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    spawn(program, &[folder.as_os_str()]);
}

/// The web page `url` opened in the default browser. Not by `explorer` on
/// Windows: given an address with a query, it opens the Documents folder.
fn open_page(url: &str) {
    let url = std::ffi::OsStr::new(url);
    if cfg!(windows) {
        spawn("rundll32", &["url.dll,FileProtocolHandler".as_ref(), url]);
    } else if cfg!(target_os = "macos") {
        spawn("open", &[url]);
    } else {
        spawn("xdg-open", &[url]);
    }
}

fn spawn(program: &str, args: &[&std::ffi::OsStr]) {
    if let Err(error) = std::process::Command::new(program).args(args).spawn() {
        warn!(target: "report", "{program} {args:?}: {error}");
    }
}

#[cfg(feature = "probes")]
mod probes;
#[cfg(feature = "probes")]
pub use probes::probes;
