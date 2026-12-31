//! `kjk space-pictures`: the experiments E12, E13 and E14 of docs/EXPERIMENTS.md. The game films a
//! scene in space without a window, and the frames of the film are compared.
//!
//! - `origin` (E12): the camera flies on while the render origin moves. The same film is made with
//!   an origin that stays, and the two are compared frame by frame.
//! - `cabin` (E13): a ship with ray-traced light turns near a star, and the camera is in its
//!   cockpit. The frames after the turn are compared with the last ones.
//! - `depth` (E14): one picture has a cockpit, a station 5 km away and a planet 20,000 km away.
//!   The ship turns slowly without a break, and pixels that blink are counted.
//!
//! A film takes 1.5 MB for each frame at 960x540. It is deleted when it is measured, and the
//! pictures that show the most are kept.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use serde_json::{Value, json};

use crate::bench::run_game;
use crate::scenes::Report;

/// How many frames of game time each film has in a second.
const FPS: usize = 60;
/// How long one run may take, with the time that it needs to load.
const LONGEST_RUN: Duration = Duration::from_secs(420);

/// A channel of a pixel has changed when it differs by more than this, of 255.
const CHANGED: u8 = 24;
/// The same for light that settles slowly.
const SETTLED: u8 = 12;

/// How much of the picture may change more than [`CHANGED`] because the origin moved, beside what
/// two films without a move differ by.
const MOST_MOVED: f64 = 0.001;
/// How much brighter or darker a channel may be on average for the same reason, of 255.
const MOST_MEAN: f64 = 0.25;
/// The light has settled when at most this share of the picture differs from the last frames.
const UNSETTLED: f64 = 0.005;
/// How long that may take, in seconds.
const SETTLES_S: f64 = 0.5;
/// How much of the picture may blink in one frame.
const MOST_BLINKS: f64 = 0.0005;

/// The three films.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Which {
    /// E12: the render origin moves while the camera flies on
    Origin,
    /// E13: light in a cabin while the ship turns
    Cabin,
    /// E14: a cockpit, a station and a planet in one picture
    Depth,
}

/// Settings of one film.
struct Look {
    name: &'static str,
    settings: &'static [(&'static str, &'static str)],
    /// The look traces rays, so it says nothing on a card that cannot.
    traces: bool,
    films: &'static [Which],
}

const LOOKS: &[Look] = &[
    Look {
        name: "msaa",
        settings: &[("display.msaa", "4"), ("display.shadows", "high")],
        traces: false,
        films: &[Which::Origin, Which::Depth],
    },
    Look {
        name: "taa",
        settings: &[("display.msaa", "taa"), ("display.shadows", "high")],
        traces: false,
        films: &[Which::Origin, Which::Depth],
    },
    Look {
        name: "fsr",
        settings: &[("display.msaa", "fsr_quality"), ("display.shadows", "high")],
        traces: false,
        films: &[Which::Origin],
    },
    Look {
        name: "dlss",
        settings: &[
            ("display.msaa", "dlss_quality"),
            ("display.shadows", "high"),
        ],
        traces: false,
        films: &[Which::Origin],
    },
    Look {
        name: "rays",
        settings: &[
            ("display.msaa", "taa"),
            ("display.shadows", "ultra"),
            ("display.rt_direct", "auto"),
            ("display.rt_gi", "true"),
            ("display.rt_reflections", "true"),
        ],
        traces: true,
        films: &[Which::Origin, Which::Cabin],
    },
];

pub struct Options {
    /// Only this film. All three without it.
    pub only: Option<Which>,
    /// Only the look with this name.
    pub look: Option<String>,
    pub size: (u32, u32),
    /// Keep the films.
    pub keep: bool,
}

/// A film on the disk, whose frames are raw RGB.
struct Film {
    file: File,
    size: [usize; 2],
    frames: usize,
}

impl Film {
    fn open(folder: &Path, name: &str) -> Result<Film, String> {
        let path = folder.join(format!("{name}.txt"));
        let text = std::fs::read_to_string(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        let mut lines = text.lines();
        let size = lines.next().and_then(|line| line.split_once('x'));
        let size =
            size.and_then(|(width, height)| Some([width.parse().ok()?, height.parse().ok()?]));
        let size: [usize; 2] = size.ok_or("the film has no size")?;
        let path = folder.join(format!("{name}.rgb"));
        let file = File::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        let long = file.metadata().map_err(|error| error.to_string())?.len() as usize;
        let frame = size[0] * size[1] * 3;
        let frames = lines.count().min(long / frame.max(1));
        if frames < 3 {
            return Err(format!("the film has only {frames} frames"));
        }
        Ok(Film { file, size, frames })
    }

    fn frame(&mut self, nth: usize) -> Result<Vec<u8>, String> {
        let mut pixels = vec![0; self.size[0] * self.size[1] * 3];
        let at = SeekFrom::Start((nth * pixels.len()) as u64);
        (self.file.seek(at))
            .and_then(|_| self.file.read_exact(&mut pixels))
            .map_err(|error| format!("frame {nth} of the film: {error}"))?;
        Ok(pixels)
    }

    fn save(&self, pixels: &[u8], path: &Path) -> Result<(), String> {
        let [width, height] = self.size.map(|side| side as u32);
        image::save_buffer(path, pixels, width, height, image::ColorType::Rgb8)
            .map_err(|error| format!("{}: {error}", path.display()))
    }
}

/// How far two pictures differ.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Apart {
    /// The share of the pixels with a channel that differs by more than a limit.
    changed: f64,
    /// The mean difference of a channel, of 255.
    mean: f64,
}

/// The pixels of a picture, each with its red, green and blue.
fn pixels_of(picture: &[u8]) -> std::slice::Iter<'_, [u8; 3]> {
    picture.as_chunks().0.iter()
}

fn apart(one: &[u8], other: &[u8], limit: u8) -> Apart {
    let (mut changed, mut sum) = (0_usize, 0_u64);
    for (one, other) in pixels_of(one).zip(pixels_of(other)) {
        let steps = [0, 1, 2].map(|channel| one[channel].abs_diff(other[channel]));
        sum += steps.iter().map(|step| u64::from(*step)).sum::<u64>();
        changed += usize::from(steps.iter().any(|step| *step > limit));
    }
    let pixels = (one.len() / 3).max(1) as f64;
    Apart {
        changed: changed as f64 / pixels,
        mean: sum as f64 / (pixels * 3.0),
    }
}

/// The pixels of `now` that differ from the frame before and from the frame after in the same
/// direction. A thing that moves changes a pixel once, and only one that flickers changes it back.
fn blinks(before: &[u8], now: &[u8], after: &[u8]) -> Vec<usize> {
    let far = i16::from(CHANGED);
    let light = |pixel: &[u8; 3]| {
        let [r, g, b] = [pixel[0], pixel[1], pixel[2]].map(i16::from);
        (r + 2 * g + b) / 4
    };
    (pixels_of(now).zip(pixels_of(before)).zip(pixels_of(after)))
        .enumerate()
        .filter(|(_, ((now, before), after))| {
            let (up, down) = (light(now) - light(before), light(now) - light(after));
            (up > far && down > far) || (up < -far && down < -far)
        })
        .map(|(at, _)| at)
        .collect()
}

/// What one run of the game left.
struct Run {
    folder: PathBuf,
}

impl Run {
    fn dump(&self, name: &str) -> Result<Value, String> {
        let path = self.folder.join(format!("{name}.json"));
        let bytes = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))
    }

    /// How many frames of a film lie between two dumps.
    fn between(&self, first: &str, last: &str) -> Result<usize, String> {
        let frame = |name: &str| {
            let dump = self.dump(name)?;
            dump["frame"]
                .as_u64()
                .ok_or("a dump has no frame")
                .map_err(str::to_string)
        };
        Ok(frame(last)?.saturating_sub(frame(first)?) as usize)
    }
}

/// One film with one look.
struct Shoot<'a> {
    exe: &'a Path,
    out: &'a Path,
    look: &'a Look,
    size: (u32, u32),
    keep: bool,
}

impl Shoot<'_> {
    /// Runs the game in `stage` with `commands`. `follows_m` is how far from the render origin the
    /// camera is when the origin moves.
    fn run(&self, stage: &str, commands: &str, follows_m: Option<f64>) -> Result<Run, String> {
        let mut settings = json!({
            "display.mode": "window",
            "display.vsync": "false",
            "display.revision": "1",
            "display.frame_gen": "off",
            "display.rt_direct": "off",
            "display.rt_gi": "false",
            "display.rt_reflections": "false",
            "game.autosave": "false",
            "feedback.tutorials": "false",
        });
        for (key, value) in self.look.settings {
            settings[*key] = json!(value);
        }
        let file = self.out.join("settings.json");
        let saves = self.out.join("saves");
        std::fs::create_dir_all(&saves)
            .and_then(|()| std::fs::write(&file, settings.to_string()))
            .map_err(|error| format!("{}: {error}", file.display()))?;
        let (width, height) = self.size;
        let mut command = Command::new(self.exe);
        command
            .args(["play", "--stage", stage, "--headless"])
            .args(["--size", &format!("{width}x{height}")])
            .args(["--cmds", commands])
            .env("KJK_SETTINGS", &file)
            .env("KJK_SAVES", &saves)
            .env("KJK_MUTE", "1")
            .env("KJK_MOVIES", "0");
        if let Some(metres) = follows_m {
            command.env("KJK_ORIGIN_FOLLOWS_M", metres.to_string());
        }
        let (folder, status) = run_game(&mut command, LONGEST_RUN)?;
        if !status.is_some_and(|status| status.success()) {
            let log = std::fs::read_to_string(folder.join("kjk.log"));
            let log = log.unwrap_or_else(|_| String::new());
            let end: Vec<&str> = log.lines().rev().take(6).collect();
            let end = end.into_iter().rev().collect::<Vec<_>>().join(" | ");
            self.clear(&folder);
            return Err(format!(
                "the game ended with {status:?}. Its log ends with {end}"
            ));
        }
        Ok(Run { folder })
    }

    fn clear(&self, folder: &Path) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(folder);
        }
    }

    /// Why this computer cannot draw the look. The film says nothing then, and it is no failure.
    fn is_left_out(&self, dump: &Value) -> Option<Value> {
        let wanted = (self.look.settings.iter())
            .find_map(|(key, value)| (*key == "display.msaa").then_some(*value))?;
        let used = dump["facts"]["render_origin"]["antialias"].as_str();
        let used = used.unwrap_or("nothing");
        let traces = dump["facts"]["ray_structures"]["traced"].as_bool() == Some(true);
        let why = match (used == wanted, self.look.traces && !traces) {
            (true, false) => return None,
            (false, _) => format!("the game draws with {used} here and not with {wanted}"),
            (true, true) => "the graphics card traces no rays".to_string(),
        };
        outln!("    left out: {why}");
        Some(json!({ "left_out": why }))
    }

    /// Every film has a sun or a planet in its sky.
    fn has_sky(report: &mut Report, dump: &Value) {
        let bodies = dump["facts"]["vehicles"]["sky_bodies"].as_u64();
        let bodies = bodies.unwrap_or(0);
        report.check(
            bodies > 0,
            format!("{bodies} suns and planets are in the sky"),
        );
    }

    fn picture(&self, name: &str) -> PathBuf {
        self.out.join(format!("{name}-{}.png", self.look.name))
    }

    /// E12. The camera flies backwards from 240 m to 360 m from the middle of the area, and the
    /// origin moves at 300 m. Two films without a move show what differs anyway.
    fn origin(&self, report: &mut Report) -> Result<Value, String> {
        const SECONDS: usize = 4;
        const NEVER_M: f64 = 1e9;
        // The game runs in the same folder, so the path stays as it is.
        let path = self.out.join("flight.txt");
        let keys = format!("0 -240 6 14 0 -2 60\n{SECONDS} -360 -6 20 0 -2 60\n");
        std::fs::write(&path, keys).map_err(|error| format!("{}: {error}", path.display()))?;
        let commands = format!(
            "wait world; tick 400; camera -240 6 14 0 -2 60; wait 300f; vehicle courier regular 2; \
             wait 10f; dump begin; roll origin {FPS}fps; tick run; path {}; wait {}f; cut; \
             dump end; quit",
            path.display(),
            SECONDS * FPS + 20
        );
        let mut runs = Vec::new();
        for follows_m in [NEVER_M, NEVER_M, 300.0] {
            match self.run("fleet:grand_ammar@5", &commands, Some(follows_m)) {
                Ok(run) => runs.push(run),
                Err(error) => {
                    runs.iter().for_each(|run: &Run| self.clear(&run.folder));
                    return Err(error);
                }
            }
        }
        let found = self.compare_origins(report, &runs);
        runs.iter().for_each(|run| self.clear(&run.folder));
        found
    }

    fn compare_origins(&self, report: &mut Report, runs: &[Run]) -> Result<Value, String> {
        let [still, _, moved] = runs else {
            return Err("a film is missing".to_string());
        };
        let end = still.dump("end")?;
        if let Some(why) = self.is_left_out(&end) {
            return Ok(why);
        }
        Self::has_sky(report, &end);
        let moves = |run: &Run, name: &str| -> Result<u64, String> {
            let dump = run.dump(name)?;
            let moves = dump["facts"]["render_origin"]["moves"].as_u64();
            moves.ok_or_else(|| "a dump does not say where the origin is".to_string())
        };
        let films = runs.iter().map(|run| Film::open(&run.folder, "origin"));
        let mut films = films.collect::<Result<Vec<Film>, String>>()?;
        let [first, second, third] = films.as_mut_slice() else {
            return Err("a film is missing".to_string());
        };
        let frames = first.frames.min(second.frames).min(third.frames);
        let (mut noise, mut shift) = (Apart::default(), Apart::default());
        let mut worst = (0.0, 0);
        for nth in 0..frames {
            let shown = first.frame(nth)?;
            let usual = apart(&shown, &second.frame(nth)?, CHANGED);
            let found = apart(&shown, &third.frame(nth)?, CHANGED);
            noise.changed = noise.changed.max(usual.changed);
            noise.mean = noise.mean.max(usual.mean);
            shift.changed = shift.changed.max(found.changed);
            shift.mean = shift.mean.max(found.mean);
            let more = found.mean - usual.mean;
            if more > worst.0 {
                worst = (more, nth);
            }
        }
        let (stays, goes) = (
            moves(still, "end")?,
            moves(moved, "end")? - moves(moved, "begin")?,
        );
        report.check(
            stays == 0 && goes == 1,
            format!("the origin moves {goes} times in one film and {stays} times in the other"),
        );
        report.check(
            shift.changed <= noise.changed * 1.5 + MOST_MOVED
                && shift.mean <= noise.mean * 1.5 + MOST_MEAN,
            format!(
                "with the move at most {:.3}% of the pixels differ and {:.3} of 255 on average, and without it {:.3}% and {:.3}. Frame {} of {frames} differs the most",
                shift.changed * 100.0,
                shift.mean,
                noise.changed * 100.0,
                noise.mean,
                worst.1
            ),
        );
        let (one, other) = (first.frame(worst.1)?, third.frame(worst.1)?);
        first.save(&one, &self.picture("origin-stays"))?;
        first.save(&other, &self.picture("origin-moves"))?;
        let steps: Vec<u8> = (one.iter().zip(&other))
            .map(|(one, other)| one.abs_diff(*other).saturating_mul(8))
            .collect();
        first.save(&steps, &self.picture("origin-difference"))?;
        Ok(json!({
            "frames": frames,
            "changed": shift.changed,
            "mean": shift.mean,
            "changed_without": noise.changed,
            "mean_without": noise.mean,
            "worst_frame": worst.1,
        }))
    }

    /// E13. The nose of the ship goes up by 50 degrees, so that the light of the star comes from
    /// another side. The ship stops, and the light has to follow it.
    fn cabin(&self, report: &mut Report) -> Result<Value, String> {
        let commands = format!(
            "wait world; seat pilot; wait 1s; seat camera cockpit; ui look to 0 0; wait 5s; \
             roll cabin {FPS}fps; dump begin; ui look to 0 50; \
             await /vehicles/seated/turns_deg_s > 5 10s; \
             await /vehicles/seated/turns_deg_s < 0.05 20s; dump still; wait 150f; cut; quit"
        );
        let run = self.run("fleet:halvane_sun@10@0@0", &commands, None)?;
        let found = self.settles(report, &run);
        self.clear(&run.folder);
        found
    }

    fn settles(&self, report: &mut Report, run: &Run) -> Result<Value, String> {
        const LAST: usize = 30;
        let dump = run.dump("still")?;
        if let Some(why) = self.is_left_out(&dump) {
            return Ok(why);
        }
        Self::has_sky(report, &dump);
        let still = run.between("begin", "still")?;
        let mut film = Film::open(&run.folder, "cabin")?;
        if film.frames < still + 2 * LAST {
            return Err(format!("the film has only {} frames", film.frames));
        }
        // The mean of the last frames, so that noise in one of them does not count.
        let mut sums = vec![0_u32; film.size[0] * film.size[1] * 3];
        for nth in film.frames - LAST..film.frames {
            let frame = film.frame(nth)?;
            (sums.iter_mut().zip(&frame)).for_each(|(sum, one)| *sum += u32::from(*one));
        }
        let end: Vec<u8> = sums.iter().map(|sum| (sum / LAST as u32) as u8).collect();
        let mut settled = still;
        for nth in still..film.frames {
            if apart(&film.frame(nth)?, &end, SETTLED).changed > UNSETTLED {
                settled = nth + 1;
            }
        }
        let after_s = (settled - still) as f64 / FPS as f64;
        report.check(
            after_s <= SETTLES_S,
            format!("the light settles {after_s:.2} s after the ship stopped"),
        );
        let turned = apart(&film.frame(0)?, &end, SETTLED);
        report.check(
            turned.changed > UNSETTLED * 4.0,
            format!(
                "the turn changes {:.1}% of the picture",
                turned.changed * 100.0
            ),
        );
        let from = (still + (SETTLES_S * FPS as f64) as usize).min(film.frames - LAST);
        let blinking = self.blinking(&mut film, from, "cabin")?;
        report.check(
            blinking.0 <= MOST_BLINKS,
            format!(
                "at most {:.3}% of the pixels blink in one frame after that",
                blinking.0 * 100.0
            ),
        );
        let (before, stops) = (film.frame(0)?, film.frame(still)?);
        film.save(&before, &self.picture("cabin-before"))?;
        film.save(&stops, &self.picture("cabin-stops"))?;
        film.save(&end, &self.picture("cabin-settled"))?;
        Ok(json!({
            "settles_s": after_s,
            "blinks": blinking.0,
            "stops_at_frame": still,
            "frames": film.frames,
        }))
    }

    /// E14. Halvane Prime has a radius of 6,100 km, so its middle is 20,000 km away.
    fn depth(&self, report: &mut Report) -> Result<Value, String> {
        // A hundredth of a degree is an eighth of a pixel. No edge is in a pixel for one frame only
        // then. The names of the ships move by whole pixels, so they are hidden.
        let turns = "ui look 0.01 0; wait 1f; ".repeat(180);
        let commands = format!(
            "wait world; seat pilot; wait 1s; seat camera cockpit; ui hotkey hide_interface; \
             ui look to 0 0; wait 5s; \
             roll depth {FPS}fps; {turns}cut; dump end; quit"
        );
        let run = self.run("fleet:halvane_prime@3.28", &commands, None)?;
        let found = self.flickers(report, &run);
        self.clear(&run.folder);
        found
    }

    fn flickers(&self, report: &mut Report, run: &Run) -> Result<Value, String> {
        let end = run.dump("end")?;
        if let Some(why) = self.is_left_out(&end) {
            return Ok(why);
        }
        Self::has_sky(report, &end);
        let mut film = Film::open(&run.folder, "depth")?;
        let (share, frame) = self.blinking(&mut film, 0, "depth")?;
        report.check(
            share <= MOST_BLINKS,
            format!(
                "at most {:.3}% of the pixels blink in one frame, and that is frame {frame} of {}",
                share * 100.0,
                film.frames
            ),
        );
        Ok(json!({ "blinks": share, "frame": frame, "frames": film.frames }))
    }

    /// The largest share of pixels that blink in one frame from frame `from` on, and that frame.
    /// The frame is kept, and so is a picture with a white dot for each pixel that blinks in any
    /// of the frames.
    fn blinking(&self, film: &mut Film, from: usize, name: &str) -> Result<(f64, usize), String> {
        let pixels = film.size[0] * film.size[1];
        let mut dots = vec![0_u8; pixels * 3];
        let (mut most, mut worst) = (0, from + 1);
        let (mut before, mut now) = (film.frame(from)?, film.frame(from + 1)?);
        for nth in from + 2..film.frames {
            let after = film.frame(nth)?;
            let found = blinks(&before, &now, &after);
            for at in &found {
                dots[at * 3..at * 3 + 3].fill(u8::MAX);
            }
            if found.len() > most {
                (most, worst) = (found.len(), nth - 1);
            }
            (before, now) = (now, after);
        }
        let shown = film.frame(worst)?;
        film.save(&shown, &self.picture(name))?;
        film.save(&dots, &self.picture(&format!("{name}-blinks")))?;
        Ok((most as f64 / pixels.max(1) as f64, worst))
    }
}

pub fn run(options: &Options) -> ExitCode {
    let mut report = Report::default();
    let out = kjk_game::run_files::artifacts().join("space-pictures");
    let exe = match std::fs::create_dir_all(&out).and_then(|()| std::env::current_exe()) {
        Ok(exe) => exe,
        Err(error) => {
            report.check(false, error.to_string());
            return report.finish(json!({}));
        }
    };
    if let Some(name) = &options.look
        && !LOOKS.iter().any(|look| look.name == name)
    {
        let names: Vec<&str> = LOOKS.iter().map(|look| look.name).collect();
        report.check(
            false,
            format!("{name} is no look. Use {}", names.join(", ")),
        );
        return report.finish(json!({}));
    }
    let mut rows = Vec::new();
    for which in [Which::Origin, Which::Cabin, Which::Depth] {
        if options.only.is_some_and(|only| only != which) {
            continue;
        }
        let looks = LOOKS.iter().filter(|look| {
            let is_asked = (options.look.as_ref()).is_none_or(|name| look.name == name);
            is_asked && look.films.contains(&which)
        });
        for look in looks {
            outln!("  {which:?} with {}", look.name);
            let shoot = Shoot {
                exe: &exe,
                out: &out,
                look,
                size: options.size,
                keep: options.keep,
            };
            let found = match which {
                Which::Origin => shoot.origin(&mut report),
                Which::Cabin => shoot.cabin(&mut report),
                Which::Depth => shoot.depth(&mut report),
            };
            let row = found.unwrap_or_else(|error| {
                report.check(false, error.clone());
                json!({ "error": error })
            });
            rows.push(json!({ "film": format!("{which:?}"), "look": look.name, "found": row }));
        }
    }
    // Without a film nothing was compared, and that is not the same as a film without a fault.
    if rows.iter().all(|row| !row["found"]["left_out"].is_null()) {
        report.check(
            false,
            "no film was measured. This computer cannot draw the looks, or no look has this film"
                .to_string(),
        );
    }
    outln!("  pictures: {}", out.display());
    report.finish(json!({ "films": rows }))
}

/// The probe group `space pictures`.
pub mod probes {
    use sim::probe::{Checks, check};

    use super::{CHANGED, Film, SETTLED, apart, blinks};

    /// The stage of the films has room for all its ships. Two that touch would push each other
    /// away, and the films would differ.
    fn fleet() -> Result<String, String> {
        use kjk_game::space_arena;
        let crafts = space_arena::fleet(space_arena::FLEET);
        let (crafts, metres) = vehicle_probes::battle::drift(crafts, 2)?;
        check(
            crafts == space_arena::FLEET + 2 && metres < 0.1,
            format!(
                "{crafts} crafts stand in front of the planet, and none goes farther than {metres:.3} m"
            ),
        )
    }

    /// An edge that moves past a pixel changes it once. A pixel that changes and changes back
    /// blinks.
    fn blinking() -> Result<String, String> {
        // Four pixels in a row. A bright edge moves from the left to the right, and the last
        // pixel flickers.
        let frame = |lights: [u8; 4]| lights.map(|light| [light; 3]).concat();
        let frames = [
            frame([200, 20, 20, 90]),
            frame([200, 200, 20, 140]),
            frame([200, 200, 200, 90]),
        ];
        let found = blinks(&frames[0], &frames[1], &frames[2]);
        let faint = blinks(&frame([50; 4]), &frame([50 + CHANGED; 4]), &frame([50; 4]));
        check(
            found == [3] && faint.is_empty(),
            format!(
                "the pixels {found:?} of 4 blink, and {} do so faintly",
                faint.len()
            ),
        )
    }

    /// A film is read as the game writes it, and its frames are compared with each other.
    fn film() -> Result<String, String> {
        let folder = std::env::temp_dir().join(format!("kjk-film-{}", std::process::id()));
        std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
        // Three frames of 2 x 2 pixels. One pixel of the second one is brighter.
        let mut pixels = vec![40_u8; 3 * 12];
        pixels[12..15].fill(80);
        let found = std::fs::write(folder.join("short.rgb"), &pixels)
            .and_then(|()| std::fs::write(folder.join("short.txt"), "2x2\n0\n16\n33\n"))
            .map_err(|error| error.to_string())
            .and_then(|()| {
                let mut film = Film::open(&folder, "short")?;
                let (first, second) = (film.frame(0)?, film.frame(1)?);
                Ok((film.frames, film.size, apart(&first, &second, SETTLED)))
            });
        let _ = std::fs::remove_dir_all(&folder);
        let (frames, size, apart) = found?;
        check(
            frames == 3 && size == [2, 2] && apart.changed == 0.25 && apart.mean == 10.0,
            format!("{frames} frames of {size:?} pixels, and the first two differ by {apart:?}"),
        )
    }

    pub fn probes() -> Checks {
        vec![
            ("the ships of the stage have room", fleet()),
            ("pixels that blink are found", blinking()),
            ("a film is read from the disk", film()),
        ]
    }
}
