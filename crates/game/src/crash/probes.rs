//! The probes of `crash` (`kjk sim probes`, group "crash").

use super::*;
use sim::probe::{Checks, check};

/// In a folder of its own under the system's temporary one:
/// - `crash.txt` holds the message, place, thread, backtrace, facts and
///   breadcrumbs, and says when the breadcrumbs could not be read;
/// - the breadcrumbs read as none while another thread holds them;
/// - a backtrace listed by its frames' places names each frame's file and
///   offset, and the running program's frames are named `kjk` whatever it
///   was started as;
/// - a backtrace is listed so only when a frame of the program has no
///   name, and a library's frame without a name keeps the short form;
/// - which earlier run ended unexpectedly;
/// - the pruning keeps the newest runs and recent crashes.
pub fn probes() -> Checks {
    let root = std::env::temp_dir().join(format!("kjk-crash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut checks = vec![
        (
            "crash_holds_everything",
            holds_everything(&root.join("everything")),
        ),
        (
            "crash_without_crumbs",
            without_crumbs(&root.join("without")),
        ),
        ("crumbs_while_held", while_held()),
        ("crash_frames_located", frames_located()),
    ];
    checks.push(("lost_device_told", lost_device_told(&root.join("lost"))));
    checks.push((
        "lost_device_render_facts",
        lost_device_render_facts(&root.join("facts")),
    ));
    checks.extend(unexpected(&root.join("runs")));
    checks.push(("prune_keeps_crashes", prune(&root.join("prune"))));
    checks.push(("software_adapter_refused", software_adapter()));
    let _ = std::fs::remove_dir_all(&root);
    checks
}

fn fresh(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())
}

fn crash_text(folder: &Path, crumbs: Option<&Breadcrumbs>) -> Result<String, String> {
    fresh(folder)?;
    write_crash(
        folder,
        "it broke",
        "src/x.rs:1:2",
        "main",
        "0: frame",
        "kjk 9.9\n",
        crumbs,
    )
    .map_err(|error| error.to_string())?;
    std::fs::read_to_string(folder.join(CRASH)).map_err(|error| error.to_string())
}

fn holds_everything(folder: &Path) -> Result<String, String> {
    let crumbs = Breadcrumbs {
        tick: 42,
        module: "end_m01aa".into(),
        area: "Command Module".into(),
        conversation: Some(("end_trask".into(), 7)),
        party: vec!["trask".into()],
        target: Some(aimed("Outcast Corpse (Empty)", "tar05_promcorpse", 1.48)),
        ..Breadcrumbs::default()
    };
    let text = crash_text(folder, Some(&crumbs))?;
    let wanted = [
        "panic: it broke",
        "at src/x.rs:1:2",
        "thread main",
        "kjk 9.9",
        "tick 42",
        "module end_m01aa (Command Module)",
        "conversation end_trask node 7",
        "party trask",
        "target Outcast Corpse (Empty) (tag tar05_promcorpse, 1.5 m)",
        "0: frame",
    ];
    let missing: Vec<&str> = wanted
        .into_iter()
        .filter(|line| !text.contains(line))
        .collect();
    check(missing.is_empty(), format!("missing {missing:?}"))
}

fn without_crumbs(folder: &Path) -> Result<String, String> {
    let text = crash_text(folder, None)?;
    check(
        text.contains("breadcrumbs: unavailable"),
        "the breadcrumbs' absence said".into(),
    )
}

/// A crash after the render device was lost is told as the driver's, and
/// any other crash is not.
fn lost_device_told(folder: &Path) -> Result<String, String> {
    let plain = folder.join("plain");
    crash_text(&plain, None)?;
    let lost = folder.join("lost");
    fresh(&lost)?;
    write_crash(
        &lost,
        &lost_line("Unknown driver at fault"),
        "the render device",
        "main",
        "",
        "kjk 9.9\n",
        None,
    )
    .map_err(|error| error.to_string())?;
    let told = (lost_device_in(&plain), lost_device_in(&lost));
    check(told == (false, true), format!("plain, lost: {told:?}"))
}

/// The crash of a lost render device lists the render facts of the last
/// frames below the build's facts.
fn lost_device_render_facts(folder: &Path) -> Result<String, String> {
    use crate::render_facts::{Fact, note, push};
    fresh(folder)?;
    note(Fact::Capsules, 77);
    push(1);
    write_crash(
        folder,
        &lost_line("Unknown driver at fault"),
        "the render device",
        "main",
        "",
        &with_render_facts("kjk 9.9\n"),
        None,
    )
    .map_err(|error| error.to_string())?;
    let text = std::fs::read_to_string(folder.join(CRASH)).map_err(|error| error.to_string())?;
    check(
        text.contains("kjk 9.9\nrender facts, a line for each") && text.contains("capsules 77"),
        text,
    )
}

/// A backtrace of this probe, listed as a build without symbols lists it
/// (`located`). Every frame with an address is written as a file and an
/// offset. Some of the frames are in the running program, and they are
/// named `kjk` (`console::PROGRAM`) even when the program was started by
/// another name, such as through a link. The probe says the name it was
/// started by. A backtrace is listed by its frames' places (`stripped`) only
/// when a frame of the program itself has no name. A frame of a library
/// without a name keeps std's short form.
fn frames_located() -> Result<String, String> {
    let full = format!("{:#}", std::backtrace::Backtrace::force_capture());
    let text = located(&full);
    let started = std::env::args_os()
        .next()
        .and_then(|path| Some(Path::new(&path).file_name()?.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "no name".to_string());
    let frames = full
        .lines()
        .filter(|line| frame(line).is_some_and(|(_, address, _)| address != 0))
        .count();
    let places: Vec<&str> = text
        .lines()
        .filter_map(|line| Some(line.split_once(": ")?.1.split_once("+0x")?.0))
        .collect();
    let own = places
        .iter()
        .filter(|name| **name == console::PROGRAM)
        .count();
    // Two made-up frames: one in this probe and one in a library that holds
    // a frame of the backtrace above. `holder` looks a frame up by the byte
    // before its address, so the probe's frame is one byte after its start.
    let program = frames_located as fn() -> Result<String, String> as usize + 1;
    let library = full
        .lines()
        .filter_map(frame)
        .map(|(_, address, _)| address)
        .find(|address| holder(*address).is_some_and(|(module, _)| module.name != console::PROGRAM))
        .ok_or("no frame of the backtrace is in a library")?;
    let named = format!("   0: {program:#x} - frames_located\n   1: {library:#x} - <unknown>\n");
    let unnamed = format!("   0: {program:#x} - <unknown>\n   1: {library:#x} - <unknown>\n");
    let short = !stripped(&named);
    let by_place = stripped(&unnamed);
    check(
        frames > 0 && places.len() == frames && own > 0 && short && by_place,
        format!(
            "started as {started}, {frames} frames, {} placed, {own} in {}, \
             an unnamed library frame keeps the short form: {short}, \
             an unnamed frame of the program lists by place: {by_place}:\n{text}",
            places.len(),
            console::PROGRAM
        ),
    )
}

fn while_held() -> Result<String, String> {
    let (held, release) = (std::sync::Barrier::new(2), std::sync::Barrier::new(2));
    std::thread::scope(|scope| {
        scope.spawn(|| {
            note(|_| {
                held.wait();
                release.wait();
            });
        });
        held.wait();
        let read = crumbs();
        release.wait();
        check(read.is_none(), format!("read while held: {read:?}"))
    })
}

/// The cases of `unexpected_end`: a folder's markers and whether it is the
/// one found.
fn unexpected(runs: &Path) -> Checks {
    let cases: [(&'static str, &[&str], bool); 6] = [
        ("unexpected_crashed", &[PLAYER, CRASH], true),
        ("unexpected_killed", &[PLAYER], true),
        ("unexpected_ended", &[PLAYER, ENDED], false),
        ("unexpected_seen", &[PLAYER, CRASH, SEEN], false),
        ("unexpected_not_a_player", &[CRASH], false),
        ("unexpected_current", &[PLAYER, CRASH], false),
    ];
    cases
        .iter()
        .enumerate()
        .map(|(n, (name, markers, found))| {
            let runs = runs.join(n.to_string());
            let folder = runs.join("20261028-120000-1");
            let current = if *name == "unexpected_current" {
                folder.clone()
            } else {
                runs.join("20261028-130000-2")
            };
            let result = fresh(&folder)
                .and_then(|()| fresh(&current))
                .and_then(|()| {
                    markers.iter().for_each(|marker| mark(&folder, marker));
                    let got = unexpected_end(&runs, &current);
                    check(
                        got.as_deref() == found.then_some(folder.as_path()),
                        format!("{got:?}"),
                    )
                });
            (*name, result)
        })
        .collect()
}

/// 12 plain runs and 3 crashed older ones, one of them crashed 31 days
/// ago: 10 plain and the 2 recent crashes stay.
fn prune(runs: &Path) -> Result<String, String> {
    let now = SystemTime::now();
    let mut folders = Vec::new();
    for n in 0..15 {
        let folder = runs.join(format!("20261028-1200{n:02}-1"));
        fresh(&folder)?;
        if n < 3 {
            crash_text(&folder, None)?;
            if n == 0 {
                let month = now - Duration::from_secs(31 * 86_400);
                std::fs::File::options()
                    .write(true)
                    .open(folder.join(CRASH))
                    .and_then(|file| file.set_modified(month))
                    .map_err(|error| error.to_string())?;
            }
        }
        folders.push(folder);
    }
    let kept = kept(folders.clone(), 10, now);
    let wanted: Vec<PathBuf> = folders[1..3].iter().chain(&folders[5..]).cloned().collect();
    check(kept == wanted, format!("kept {} of 15", kept.len()))
}

/// A run with a window refuses a software renderer and nothing else. A
/// headless run and a run with `KJK_SOFTWARE_RENDERER=1` take it.
fn software_adapter() -> Result<String, String> {
    use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu, Other, VirtualGpu};
    // Each case: the adapter, headless, allowed, and whether it is refused.
    let cases = [
        (Cpu, false, false, true),
        (Cpu, true, false, false),
        (Cpu, false, true, false),
        (IntegratedGpu, false, false, false),
        (DiscreteGpu, false, false, false),
        (VirtualGpu, false, false, false),
        (Other, false, false, false),
    ];
    let wrong: Vec<String> = cases
        .iter()
        .filter(|(device, headless, allowed, refused)| {
            refuses_adapter(*device, *headless, *allowed) != *refused
        })
        .map(|case| format!("{case:?}"))
        .collect();
    check(wrong.is_empty(), format!("wrong for {wrong:?}"))
}
