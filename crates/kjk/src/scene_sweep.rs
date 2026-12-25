//! `kjk dialogue sweep k1 <module>`: every conversation a module's headless
//! runs start, filmed, on one page for review (scene mode's sweep,
//! `docs/DIALOGUE.md`).
//!
//! - **The runs.** One from the module's entry, or one for each of its
//!   lines in `data/dialogue/k1.sweep` (the flags that set its story up),
//!   stepped as `kjk dialogue run` steps one (`dialogue_verbs::play`, with
//!   JA's animation table, as `kjk play` has it), its player reading each
//!   reply set `READ_MS` before taking the first. Each conversation that
//!   held the world (S1: a party one, or one the player stood in) and said
//!   something is a scene, from its first line shown.
//! - **The films.** Each scene is `kjk play` of the same run, headless, its
//!   `record` from the scene's first line until three lines after its
//!   first reply set (12 s at least, 60 at most; `scenes`): the player's
//!   `--moves` send the same commands the run's did (looking the arrival's
//!   way, each answer from the moment the run made it), so it plays the
//!   same conversations at the same times. Its transcript says whether it
//!   did.
//! - **The page.** `index.html` in the run folder: every film with its
//!   DLG, its first words, when it starts and ends and the run's flags;
//!   `facts.json` the same.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;

use clap::Parser;
use serde_json::json;
use sim::module::ObjectKind;
use sim::script::dialogue::Line;
use vfs::{Discovery, Game};

use crate::dialogue_verbs::{Played, Run, Step, play_watched};
use crate::lifecycle::Installer;
use crate::transcript::text;

/// How long a scene is filmed (ms of game time): at least, at most, and
/// how many of its lines after its first reply set (`scenes`); and at how
/// many frames a second.
const LEAST_CLIP_MS: u64 = 12_000;
const MOST_CLIP_MS: u64 = 60_000;
const LINES_AFTER: u32 = 3;
const FPS: u32 = 12;
/// How long the player reads each reply set before answering (ms), so its
/// shot is filmed.
const READ_MS: u64 = 2000;

/// A line of `data/dialogue/<game>.sweep` after its module: the flags of
/// `kjk play` it sets the run up with, and how long the run is stepped.
#[derive(Parser)]
#[command(no_binary_name = true)]
pub(crate) struct Hint {
    #[arg(long)]
    arrive: Option<String>,
    #[arg(long = "global", value_parser = crate::by_hand::parse_global)]
    globals: Vec<(String, i32)>,
    #[arg(long)]
    talk: Option<String>,
    #[arg(long)]
    made: Option<String>,
    #[arg(long = "item", value_parser = crate::by_hand::parse_item)]
    items: Vec<(String, u16)>,
    #[arg(long = "skill")]
    skills: Vec<String>,
    #[arg(long = "party")]
    party: Vec<String>,
    #[arg(long, default_value_t = 60)]
    seconds: u64,
}

impl Hint {
    /// The run it asks of `dialogue_verbs::play`.
    pub(crate) fn run(&self) -> Result<Run, String> {
        Ok(Run {
            seconds: self.seconds,
            arrive: self.arrive.clone(),
            globals: self.globals.clone(),
            talk: crate::by_hand::talk(self.talk.clone(), None),
            items: self.items.clone(),
            skills: self
                .skills
                .iter()
                .map(|skill| crate::by_hand::parse_skill(skill))
                .collect::<Result<_, _>>()?,
            made: self.made.as_deref().map(crate::parse_made).transpose()?,
            party: self.party.clone(),
            picks: Vec::new(),
            read_ms: READ_MS,
            added: None,
            placed_party: Vec::new(),
            quests: Vec::new(),
            after_ms: None,
        })
    }

    /// Its flags as `kjk play` takes them.
    pub(crate) fn play_flags(&self) -> Vec<String> {
        let mut flags = Vec::new();
        let mut flag = |name: &str, value: String| flags.extend([format!("--{name}"), value]);
        for (name, value) in [
            ("arrive", &self.arrive),
            ("talk", &self.talk),
            ("made", &self.made),
        ] {
            if let Some(value) = value {
                flag(name, value.clone());
            }
        }
        for (name, value) in &self.globals {
            flag("global", format!("{name}={value}"));
        }
        for (template, count) in &self.items {
            flag("item", format!("{template}={count}"));
        }
        for skill in &self.skills {
            flag("skill", skill.clone());
        }
        for template in &self.party {
            flag("party", template.clone());
        }
        flags
    }
}

/// The runs `data/dialogue/<game>.sweep` gives `module` (`#` starts a
/// comment), or one plain run.
pub(crate) fn hints(game: &str, module: &str) -> Result<Vec<Hint>, String> {
    let path = Path::new("data/dialogue").join(format!("{game}.sweep"));
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    let mut hints = Vec::new();
    for line in text.lines() {
        let mut words = line.split('#').next().unwrap_or("").split_whitespace();
        if words.next() != Some(module) {
            continue;
        }
        let hint =
            Hint::try_parse_from(words).map_err(|error| format!("{}: {error}", path.display()))?;
        hints.push(hint);
    }
    if hints.is_empty() {
        hints.push(Hint::try_parse_from(std::iter::empty::<&str>()).map_err(|e| e.to_string())?);
    }
    Ok(hints)
}

/// A conversation a run started: its DLG, the entry it opened on, when it
/// starts and when its film ends (ms), and its first words, "who: what".
struct Scene {
    dialog: String,
    entry: u32,
    ms: u64,
    end_ms: u64,
    said: String,
}

/// The conversations `played` started that held the world and said
/// something, in the order they started, each filmed (`Scene::end_ms`)
/// until `LINES_AFTER` lines after its first reply set have played, else
/// until it ends: at least `LEAST_CLIP_MS`, at most `MOST_CLIP_MS`.
fn scenes(played: &Played, installer: &Installer) -> Vec<Scene> {
    let talk = |strref| installer.text(strref);
    let report = played.world.script_report();
    let mut started: Vec<(u32, Scene)> = Vec::new();
    for line in &report.talk {
        let Line::Entry {
            ms,
            id,
            dialog,
            entry,
            speaker,
            ..
        } = line
        else {
            continue;
        };
        if !played.holding.contains(id) {
            continue;
        }
        let at = match started.iter().position(|(seen, _)| seen == id) {
            Some(at) => at,
            None => {
                started.push((
                    *id,
                    Scene {
                        dialog: dialog.clone(),
                        entry: *entry,
                        ms: *ms,
                        end_ms: ms + MOST_CLIP_MS,
                        said: String::new(),
                    },
                ));
                started.len() - 1
            }
        };
        let scene = &mut started[at].1;
        let words = played
            .library
            .dialogue(dialog)
            .and_then(|dlg| dlg.entries.get(*entry as usize))
            .map_or_else(String::new, |node| text(&talk, node));
        if scene.said.is_empty() && !words.is_empty() {
            let who = played
                .names
                .get(&speaker.0)
                .cloned()
                .unwrap_or_else(|| format!("#{}", speaker.0));
            scene.said = format!("{who}: {words}");
        }
    }
    for (id, scene) in &mut started {
        let (mut offered, mut after) = (false, 0);
        let mut end = None;
        for line in &report.talk {
            match line {
                Line::Offered { id: of, .. } if of == id => offered = true,
                Line::Entry { id: of, ms, .. } if of == id && offered => {
                    after += 1;
                    if after > LINES_AFTER {
                        end = Some(*ms);
                        break;
                    }
                }
                Line::Ended { id: of, ms, .. } if of == id => {
                    end = Some(*ms);
                    break;
                }
                _ => {}
            }
        }
        scene.end_ms = end
            .unwrap_or(scene.end_ms)
            .clamp(scene.ms + LEAST_CLIP_MS, scene.ms + MOST_CLIP_MS);
    }
    started
        .into_iter()
        .map(|(_, scene)| scene)
        .filter(|scene| !scene.said.is_empty())
        .collect()
}

/// The `--moves` under which `kjk play`'s player sends what `played`'s
/// sent: looking the arrival's way, each answer from the ms it was made,
/// the last held to `end_ms`.
fn moves(played: &Played, end_ms: u64) -> String {
    let mut segments = Vec::new();
    let (mut from, mut reply) = (0, String::new());
    for &(ms, nth) in &played.answers {
        segments.push(format!("{}ms{reply}", ms - from));
        (from, reply) = (ms, format!(" reply {nth}"));
    }
    segments.push(format!("{}ms{reply}", end_ms.saturating_sub(from).max(1)));
    segments[0].push_str(&format!(" yaw {}", played.yaw));
    segments.join("; ")
}

/// What a film came to: its video in the sweep's folder, and when its own
/// run showed the scene's first line (none: not at all).
struct Film {
    video: Result<String, String>,
    shown_s: Option<f64>,
}

/// `scene` filmed by a headless `kjk play` of `module` set up by `hint`,
/// as `name`.mp4 in `folder`; the child's own run folder goes once its
/// video and transcript are read.
fn film(
    module: &str,
    hint: &Hint,
    played: &Played,
    scene: &Scene,
    name: &str,
    size: Option<(u32, u32)>,
    folder: &Path,
) -> Result<Film, String> {
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let from = scene.ms as f64 / 1000.0;
    let to = scene.end_ms as f64 / 1000.0;
    let log_path = folder.join(format!("{name}.log"));
    let log = std::fs::File::create(&log_path)
        .map_err(|error| format!("{}: {error}", log_path.display()))?;
    let mut command = Command::new(exe);
    command
        .args(["play", "--stage", module])
        .args(hint.play_flags())
        .args(["--moves", &moves(played, scene.end_ms + 1000)])
        .args(["--headless", "--cmds"])
        .arg(format!(
            "wait world; record {name} {from:.3} {to:.3} {FPS}; quit"
        ));
    if let Some((width, height)) = size {
        command.args(["--size", &format!("{width}x{height}")]);
    }
    let status = command
        .stdout(Stdio::null())
        .stderr(log)
        .status()
        .map_err(|error| error.to_string())?;
    let log = std::fs::read_to_string(&log_path).unwrap_or_else(|_| String::new());
    let child = crate::run_folder::run_folder(&log).ok_or(format!("{name}: no run folder ({status})"))?;
    let video = format!("{name}.mp4");
    let copied = std::fs::copy(child.join(&video), folder.join(&video))
        .map(|_| video)
        .map_err(|error| format!("{name}.mp4: {error} ({status})"));
    let shown_s = std::fs::read_to_string(child.join("transcript.txt"))
        .ok()
        .and_then(|transcript| shown_at(&transcript, scene));
    if child.starts_with(crate::run_files::runs()) {
        let _ = std::fs::remove_dir_all(&child);
    }
    if copied.is_ok() {
        let _ = std::fs::remove_file(&log_path);
    }
    Ok(Film {
        video: copied,
        shown_s,
    })
}

/// When a transcript (`transcript::transcript`'s lines) shows `scene`'s
/// first line, in seconds.
fn shown_at(transcript: &str, scene: &Scene) -> Option<f64> {
    let tag = format!("({} E{}", scene.dialog, scene.entry);
    transcript
        .lines()
        .filter(|line| line.contains(&format!("{tag})")) || line.contains(&format!("{tag},")))
        .find_map(|line| line.trim_start().split_once('s')?.0.parse().ok())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathState {
    Walking,
    Standing,
    Sliding,
    Pushed,
    PassThrough,
    Jumped,
}

impl PathState {
    fn stroke(self) -> (&'static str, bool) {
        match self {
            Self::Walking => ("#38bdf8", false),
            Self::Standing => ("#facc15", false),
            Self::Sliding => ("#fb923c", false),
            Self::Pushed => ("#c084fc", false),
            Self::PassThrough => ("#f43f5e", false),
            Self::Jumped => ("#ef4444", true),
        }
    }
}

#[derive(Clone, Copy)]
struct BodyTick {
    ms: u64,
    pos: [f32; 2],
    state: PathState,
    active_mover: bool,
}

/// Top-down SVG drawing for `scene` (`[scene.ms ..= scene.end_ms]`): walkmesh
/// faces, `.pwk` footprints, doors, triggers, marks, bodies, and each mover's
/// path coloured by state.
fn render_scene_svg(
    level: &sim::Level,
    names: &BTreeMap<u32, String>,
    traces: &BTreeMap<u32, Vec<BodyTick>>,
    scene: &Scene,
) -> String {
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    let mut active_ids = Vec::new();

    for (&id, samples) in traces {
        let window: Vec<&BodyTick> = samples
            .iter()
            .filter(|t| t.ms >= scene.ms && t.ms <= scene.end_ms)
            .collect();
        if window.is_empty() {
            continue;
        }
        let first = window[0].pos;
        let moved = window.iter().any(|t| {
            t.active_mover
                || t.state == PathState::Pushed
                || ((t.pos[0] - first[0]).hypot(t.pos[1] - first[1]) > 0.08)
        });
        if moved {
            active_ids.push(id);
            for t in &window {
                min_x = min_x.min(t.pos[0]);
                max_x = max_x.max(t.pos[0]);
                min_y = min_y.min(t.pos[1]);
                max_y = max_y.max(t.pos[1]);
            }
        }
    }
    if min_x > max_x {
        for samples in traces.values() {
            if let Some(t) = samples
                .iter()
                .find(|t| t.ms >= scene.ms && t.ms <= scene.end_ms)
            {
                min_x = min_x.min(t.pos[0]);
                max_x = max_x.max(t.pos[0]);
                min_y = min_y.min(t.pos[1]);
                max_y = max_y.max(t.pos[1]);
            }
        }
    }
    if min_x > max_x {
        (min_x, max_x, min_y, max_y) = (-10.0, 10.0, -10.0, 10.0);
    }
    let pad = 4.5f32;
    min_x -= pad;
    max_x += pad;
    min_y -= pad;
    max_y += pad;
    let cx = 0.5 * (min_x + max_x);
    let cy = 0.5 * (min_y + max_y);
    let half_w = (0.5 * (max_x - min_x)).max(6.0);
    let half_h = (0.5 * (max_y - min_y)).max(6.0);
    let (vx0, vx1, vy0, vy1) = (cx - half_w, cx + half_w, cy - half_h, cy + half_h);
    let in_view = |x: f32, y: f32| x >= vx0 - 2.0 && x <= vx1 + 2.0 && y >= vy0 - 2.0 && y <= vy1 + 2.0;

    let svg_w = 560.0f32;
    let scale = svg_w / (vx1 - vx0).max(1.0);
    let svg_h = ((vy1 - vy0) * scale).clamp(320.0, 640.0);
    let sx = |wx: f32| (wx - vx0) * scale;
    let sy = |wy: f32| (vy1 - wy) * scale;

    let mut out = String::with_capacity(16384);
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {svg_w:.0} {svg_h:.0}\">"
    );
    let _ = writeln!(
        out,
        "<rect width=\"{svg_w:.0}\" height=\"{svg_h:.0}\" fill=\"#0f141b\"/>"
    );

    if let Some(nav) = level.nav() {
        let placed = level.placed();
        for face in &nav.faces {
            if !face.corners.iter().any(|c| in_view(c[0], c[1])) {
                continue;
            }
            let kind = face
                .entity
                .and_then(|idx| placed.get(idx as usize))
                .map(|o| o.kind);
            let (fill, stroke) = match kind {
                Some(ObjectKind::Placeable) => ("#4a2525", "#9f4a4a"),
                Some(ObjectKind::Door) => ("#22392a", "#4e8f63"),
                _ if face.steep => ("#262238", "#3b3556"),
                _ => ("#1b2430", "#293545"),
            };
            let [a, b, c] = face.corners;
            let _ = writeln!(
                out,
                "<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\" fill=\"{fill}\" stroke=\"{stroke}\" stroke-width=\"0.7\"/>",
                sx(a[0]),
                sy(a[1]),
                sx(b[0]),
                sy(b[1]),
                sx(c[0]),
                sy(c[1]),
            );
        }
    }

    for obj in level.placed().iter() {
        match obj.kind {
            ObjectKind::Trigger if obj.geometry.len() >= 3 => {
                let pts: Vec<[f32; 2]> = obj
                    .geometry
                    .iter()
                    .map(|p| [obj.position[0] + p[0], obj.position[1] + p[1]])
                    .collect();
                if pts.iter().any(|p| in_view(p[0], p[1])) {
                    let poly = pts
                        .iter()
                        .map(|p| format!("{:.1},{:.1}", sx(p[0]), sy(p[1])))
                        .collect::<Vec<_>>()
                        .join(" ");
                    let _ = writeln!(
                        out,
                        "<polygon points=\"{poly}\" fill=\"none\" stroke=\"#6366f1\" stroke-width=\"1\" stroke-dasharray=\"3,3\"/>"
                    );
                }
            }
            ObjectKind::Waypoint if in_view(obj.position[0], obj.position[1]) => {
                let (px, py) = (sx(obj.position[0]), sy(obj.position[1]));
                let _ = writeln!(
                    out,
                    "<polygon points=\"{:.1},{:.1} {:.1},{:.1} {:.1},{:.1} {:.1},{:.1}\" fill=\"#eab308\"/>",
                    px,
                    py - 3.5,
                    px + 3.5,
                    py,
                    px,
                    py + 3.5,
                    px - 3.5,
                    py
                );
                if !obj.tag.is_empty() {
                    let _ = writeln!(
                        out,
                        "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"#fde047\" font-size=\"9\" font-family=\"monospace\">{}</text>",
                        px + 5.0,
                        py - 2.0,
                        escape(&obj.tag)
                    );
                }
            }
            _ => {}
        }
    }

    // Static bystanders in viewport.
    for (&id, samples) in traces {
        if active_ids.contains(&id) {
            continue;
        }
        let Some(t) = samples
            .iter()
            .find(|t| t.ms >= scene.ms && t.ms <= scene.end_ms)
        else {
            continue;
        };
        if !in_view(t.pos[0], t.pos[1]) {
            continue;
        }
        let (px, py) = (sx(t.pos[0]), sy(t.pos[1]));
        let _ = writeln!(
            out,
            "<circle cx=\"{px:.1}\" cy=\"{py:.1}\" r=\"3.5\" fill=\"#475569\" stroke=\"#94a3b8\" stroke-width=\"0.8\"/>"
        );
    }

    // Active mover trajectories coloured by state.
    for &id in &active_ids {
        let Some(samples) = traces.get(&id) else {
            continue;
        };
        let window: Vec<&BodyTick> = samples
            .iter()
            .filter(|t| t.ms >= scene.ms && t.ms <= scene.end_ms)
            .collect();
        if window.is_empty() {
            continue;
        }
        for pair in window.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (color, dashed) = b.state.stroke();
            if b.state == PathState::Standing {
                let _ = writeln!(
                    out,
                    "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"1.6\" fill=\"{color}\"/>",
                    sx(b.pos[0]),
                    sy(b.pos[1]),
                );
                continue;
            }
            let dash = if dashed {
                " stroke-dasharray=\"4,2\""
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "<line x1=\"{:.1}\" y1=\"{:.1}\" x2=\"{:.1}\" y2=\"{:.1}\" stroke=\"{color}\" stroke-width=\"2.2\" stroke-linecap=\"round\"{dash}/>",
                sx(a.pos[0]),
                sy(a.pos[1]),
                sx(b.pos[0]),
                sy(b.pos[1]),
            );
        }
        let start = window[0].pos;
        let end = window[window.len() - 1].pos;
        let label = names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("#{id}"));
        let _ = writeln!(
            out,
            "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"3.5\" fill=\"none\" stroke=\"#e2e8f0\" stroke-width=\"1.4\"/>",
            sx(start[0]),
            sy(start[1]),
        );
        let _ = writeln!(
            out,
            "<circle cx=\"{:.1}\" cy=\"{:.1}\" r=\"3.8\" fill=\"#38bdf8\" stroke=\"#0f172a\" stroke-width=\"1.2\"/>",
            sx(end[0]),
            sy(end[1]),
        );
        let _ = writeln!(
            out,
            "<text x=\"{:.1}\" y=\"{:.1}\" fill=\"#f8fafc\" font-size=\"10\" font-family=\"system-ui,sans-serif\">{}</text>",
            sx(end[0]) + 5.0,
            sy(end[1]) + 3.0,
            escape(&label),
        );
    }

    // Legend bar.
    let legend_y = svg_h - 10.0;
    let items = [
        ("walk", "#38bdf8"),
        ("stand", "#facc15"),
        ("slide", "#fb923c"),
        ("pushed", "#c084fc"),
        ("pass", "#f43f5e"),
        ("jump", "#ef4444"),
        ("pwk", "#9f4a4a"),
        ("mark", "#eab308"),
    ];
    let _ = writeln!(
        out,
        "<rect x=\"6\" y=\"{:.1}\" width=\"412\" height=\"16\" rx=\"3\" fill=\"#0b0f14\" fill-opacity=\"0.85\"/>",
        legend_y - 12.0
    );
    for (idx, (label, color)) in items.iter().enumerate() {
        let lx = 12.0 + idx as f32 * 50.0;
        let _ = writeln!(
            out,
            "<circle cx=\"{lx:.1}\" cy=\"{:.1}\" r=\"3\" fill=\"{color}\"/><text x=\"{:.1}\" y=\"{legend_y:.1}\" fill=\"#cbd5e1\" font-size=\"9\" font-family=\"system-ui,sans-serif\">{label}</text>",
            legend_y - 3.0,
            lx + 6.0,
        );
    }
    out.push_str("</svg>\n");
    out
}

fn boundary_edges_2d(level: &sim::Level) -> Vec<([f32; 2], [f32; 2])> {
    let Some(nav) = level.nav() else {
        return Vec::new();
    };
    let placed = level.placed();
    let is_pl = |idx: u32| {
        placed
            .get(idx as usize)
            .is_some_and(|o| o.kind == ObjectKind::Placeable)
    };
    let mut segs = Vec::new();
    for face in &nav.faces {
        let own_pl = face.entity.filter(|&e| is_pl(e));
        for side in 0..3 {
            let a = face.corners[side];
            let b = face.corners[(side + 1) % 3];
            let portal = face.portals.iter().find(|p| {
                (collision::nav::flat_length(p.a, a) < 0.03
                    && collision::nav::flat_length(p.b, b) < 0.03)
                    || (collision::nav::flat_length(p.a, b) < 0.03
                        && collision::nav::flat_length(p.b, a) < 0.03)
            });
            match portal {
                None if own_pl.is_none() => segs.push(([a[0], a[1]], [b[0], b[1]])),
                Some(p) => {
                    let other_pl = nav.faces[p.to as usize].entity.filter(|&e| is_pl(e));
                    if own_pl.is_none() && other_pl.is_some() {
                        segs.push(([p.a[0], p.a[1]], [p.b[0], p.b[1]]));
                    }
                }
                _ => {}
            }
        }
    }
    segs
}

fn near_wall_edge(pos: [f32; 2], edges: &[([f32; 2], [f32; 2])]) -> bool {
    edges.iter().any(|&(a, b)| {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq <= 1e-8 {
            0.0
        } else {
            (((pos[0] - a[0]) * dx + (pos[1] - a[1]) * dy) / len_sq).clamp(0.0, 1.0)
        };
        let qx = a[0] + dx * t;
        let qy = a[1] + dy * t;
        (pos[0] - qx).hypot(pos[1] - qy) <= 0.045
    })
}

fn record_step_traces(
    step: &Step,
    edges: &[([f32; 2], [f32; 2])],
    prev: &mut BTreeMap<u32, [f32; 2]>,
    traces: &mut BTreeMap<u32, Vec<BodyTick>>,
) {
    let living: Vec<(u32, [f32; 2])> = step
        .snapshot
        .entities
        .iter()
        .filter(|e| e.player.is_some() && e.fighter.as_ref().is_none_or(|f| f.alive()))
        .map(|e| (e.id.0, [e.position[0], e.position[1]]))
        .collect();
    for entity in &step.snapshot.entities {
        let Some(player) = &entity.player else {
            continue;
        };
        if entity.fighter.as_ref().is_some_and(|f| !f.alive()) {
            continue;
        }
        let pos = [entity.position[0], entity.position[1]];
        let step_m = prev
            .insert(entity.id.0, pos)
            .map_or(0.0, |was| (pos[0] - was[0]).hypot(pos[1] - was[1]));
        let active_mover = entity
            .fighter
            .as_ref()
            .is_some_and(|f| f.mind.moving || f.mind.walker.is_some());
        let commanded = entity
            .fighter
            .as_ref()
            .is_some_and(|f| f.last_command.forward != 0 || f.last_command.right != 0);
        let overlaps_other = living.iter().any(|&(other_id, other_pos)| {
            other_id != entity.id.0 && (pos[0] - other_pos[0]).hypot(pos[1] - other_pos[1]) < 0.50
        });
        let in_stage2 = entity
            .fighter
            .as_ref()
            .and_then(|f| f.mind.walker)
            .is_some_and(|w| w.stage == 2);
        let yielding = entity
            .fighter
            .as_ref()
            .is_some_and(|f| f.mind.yield_step.is_some());
        let state = if step_m > 0.50 {
            PathState::Jumped
        } else if step_m > 0.01 && (yielding || (!active_mover && !commanded)) {
            PathState::Pushed
        } else if in_stage2 || (step_m > 0.005 && active_mover && overlaps_other) {
            PathState::PassThrough
        } else if step_m > 0.005
            && (player.flags & sim::motion::motion_flags::CARRIED != 0)
            && near_wall_edge(pos, edges)
        {
            PathState::Sliding
        } else if active_mover && step_m <= 0.002 {
            PathState::Standing
        } else {
            PathState::Walking
        };
        traces
            .entry(entity.id.0)
            .or_insert_with(Vec::new)
            .push(BodyTick {
                ms: step.now,
                pos,
                state,
                active_mover,
            });
    }
}

/// The review page: a card a film and its top-down path SVG.
fn page(module: &str, cards: &[serde_json::Value]) -> String {
    let mut body = String::new();
    for card in cards {
        let text = |key: &str| escape(card[key].as_str().unwrap_or(""));
        let note = match (card["video"].as_str(), card["agrees"].as_bool()) {
            (None, _) => format!("<p class=off>no film: {}</p>", text("error")),
            (Some(_), Some(false)) => format!(
                "<p class=off>the film's run showed this line at {}</p>",
                card["shown_s"]
                    .as_f64()
                    .map_or("no time".into(), |s| format!("{s:.2} s"))
            ),
            _ => String::new(),
        };
        let video = card["video"]
            .as_str()
            .map(|video| {
                format!(
                    "<video src=\"{}\" controls preload=metadata></video>",
                    escape(video)
                )
            })
            .unwrap_or_else(String::new);
        let svg = card["svg"]
            .as_str()
            .map(|svg| {
                format!(
                    "<img class=map src=\"{}\" alt=\"top-down path map\" loading=lazy>",
                    escape(svg)
                )
            })
            .unwrap_or_else(String::new);
        body.push_str(&format!(
            "<section><h2>{} E{}</h2><p class=said>{}</p><p class=meta>{:.2} to {:.2} s, run: {}</p>{note}<div class=pair>{video}{svg}</div></section>\n",
            text("dialog"),
            card["entry"],
            text("said"),
            card["start_s"].as_f64().unwrap_or(0.0),
            card["end_s"].as_f64().unwrap_or(0.0),
            text("run"),
        ));
    }
    format!(
        "<!doctype html>\n<html><head><meta charset=utf-8><meta name=viewport content=\"width=device-width\">\
         <title>{module} conversations</title><style>\
         body{{font:15px system-ui,sans-serif;margin:16px;background:#111;color:#ddd}}\
         main{{display:grid;grid-template-columns:repeat(auto-fill,minmax(680px,1fr));gap:16px}}\
         section{{background:#1c1c1c;padding:12px;border-radius:6px}}\
         h2{{font-size:16px;margin:0 0 6px}} .said{{margin:0 0 4px}} .meta{{color:#999;margin:0 0 8px;font-size:13px}}\
         .off{{color:#f88}} .pair{{display:grid;grid-template-columns:1fr 1fr;gap:10px;align-items:start}}\
         video,.map{{width:100%;border-radius:4px}}</style></head>\
         <body><h1>{module}: every conversation, from its first line</h1><main>\n{body}</main></body></html>\n"
    )
}

/// Films every conversation `module`'s runs start (see the module's doc)
/// at `size`, into one run folder with its page and top-down SVG maps.
pub fn sweep(
    discovery: &Discovery,
    game: &str,
    module: &str,
    size: Option<(u32, u32)>,
) -> ExitCode {
    let go = || -> Result<(PathBuf, Vec<serde_json::Value>), String> {
        if Game::from_key(game) != Some(Game::Kotor1) {
            return Err(format!("{game}: k1 (kjk play stages K1's modules)"));
        }
        let hints = hints(game, module)?;
        let (anims, _) = crate::stage::anims(discovery);
        let installer = Installer::new(discovery, Game::Kotor1, Arc::new(anims))?;
        let folder = crate::run_files::create_run_folder()
            .map_err(|error| format!("the run folder: {error}"))?;
        eprintln!("run folder: {}", folder.display());
        let mut cards = Vec::new();
        for hint in &hints {
            let mut edges: Option<Vec<([f32; 2], [f32; 2])>> = None;
            let mut prev: BTreeMap<u32, [f32; 2]> = BTreeMap::new();
            let mut traces: BTreeMap<u32, Vec<BodyTick>> = BTreeMap::new();
            let played = play_watched(&installer, module, &hint.run()?, &mut |step| {
                let wall_edges = edges.get_or_insert_with(|| boundary_edges_2d(step.level));
                record_step_traces(step, wall_edges, &mut prev, &mut traces);
                true
            })?;
            let flags = hint.play_flags().join(" ");
            for scene in scenes(&played, &installer) {
                let name = format!("{:02}-{}", cards.len() + 1, scene.dialog);
                eprintln!("{name}: from {:.2} s", scene.ms as f64 / 1000.0);
                let svg_name = format!("{name}.svg");
                let svg_body =
                    render_scene_svg(played.world.level(), &played.names, &traces, &scene);
                std::fs::write(folder.join(&svg_name), svg_body)
                    .map_err(|error| format!("{svg_name}: {error}"))?;
                let film = film(module, hint, &played, &scene, &name, size, &folder)?;
                let start_s = scene.ms as f64 / 1000.0;
                cards.push(json!({
                    "name": name,
                    "dialog": scene.dialog,
                    "entry": scene.entry,
                    "said": scene.said,
                    "start_s": start_s,
                    "end_s": scene.end_ms as f64 / 1000.0,
                    "run": if flags.is_empty() { "from the entry".to_string() } else { flags.clone() },
                    "svg": svg_name,
                    "video": film.video.as_ref().ok(),
                    "error": film.video.as_ref().err(),
                    "shown_s": film.shown_s,
                    "agrees": film.shown_s.is_some_and(|shown| (shown - start_s).abs() < 0.015),
                }));
            }
        }
        std::fs::write(folder.join("index.html"), page(module, &cards))
            .map_err(|error| format!("index.html: {error}"))?;
        Ok((folder, cards))
    };
    match go() {
        Ok((folder, cards)) => {
            let films = cards
                .iter()
                .filter(|card| card["video"].is_string())
                .count();
            let agree = cards.iter().filter(|card| card["agrees"] == true).count();
            println!(
                "{module}: {} conversations, {films} filmed, {agree} at the run's time; {}",
                cards.len(),
                folder.join("index.html").display()
            );
            crate::run_files::write_facts_in(&folder, json!({ "module": module, "scenes": cards }));
            if films == cards.len() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
