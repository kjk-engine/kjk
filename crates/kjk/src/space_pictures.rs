//! `kjk space-pictures`: films three flights in the space stage and judges the films. These are
//! the experiments E12, E13 and E14 of `docs/EXPERIMENTS.md`.
//!
//! Each flight is a run of `kjk play --headless` with a list of console commands. The flights use
//! the plain stage without a host, because a film can then hold the world and move it by exactly
//! one frame's time. So two films of one flight show the same moments.
//!
//! A film is judged by its blocks of 8 by 8 pixels. The numbers in this file are the first limits.
//! Nobody has compared them with films that a person calls good or bad yet.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use bevy::math::{DQuat, DVec3};
use kjk_game::space_arena;
use serde_json::{Value, json};
use sim::InternId;
use vfs::Game;

use crate::discover;
use crate::scenes::Report;

const WIDTH: usize = 640;
const HEIGHT: usize = 360;
const FPS: usize = 60;
/// A block of the picture is so many pixels wide and high.
const BLOCK: usize = 8;

/// The origin of the picture moves each time the camera is this far away from it, in metres. In
/// the game this is 4,000 m, so a short flight would show no move.
const FOLLOWS_M: f64 = 150.0;
/// The other film of the same flight has no move at all, because the ship never gets this far.
const NEVER_M: f64 = 1.0e9;
/// The film of the flight has at least so many moves.
const LEAST_MOVES: usize = 5;
/// A ghost of the picture before a move would be seen in so many frames after it.
const GHOST_FRAMES: usize = 20;
/// Differences up to this many steps of 255 are not seen.
const UNSEEN: f32 = 4.0;
/// How much larger a difference may be at a move than it is without one.
const LARGER: f32 = 1.5;

/// The sound is compared in windows of so many seconds.
const WINDOW_S: f64 = 0.02;
/// Jumps of the loudness and between two samples up to these shares of full loudness are not
/// heard.
const UNHEARD_JUMP: f32 = 0.02;
const UNHEARD_STEP: f32 = 0.05;

/// The light in the cabin settles in so many frames after the ship stops turning.
const SETTLES: usize = FPS / 2;
/// After that no block may be further from its last brightness than this many steps of 255.
const SETTLED: f32 = 6.0;
/// A camera that turns by less than this in a frame stands still, in degrees.
const STILL_DEG: f64 = 0.01;
/// The ship turns by at least so many degrees in the film.
const LEAST_TURN_DEG: f64 = 30.0;

/// A block flickers when it jumps by more than `UNSEEN` and comes back so many times in a second.
const FLICKERS: usize = 4;

/// The station is so far away in the picture with the planet, in metres, and the planet in
/// kilometres.
const STATION_M: [f64; 2] = [4_000.0, 6_000.0];
const PLANET_KM: f64 = 20_000.0;
const STATION: &str = "kjk.space:station/halvane_waystation";
const PLANET: &str = "kjk.space:body/halvane_prime";

/// The commands with which each flight begins. The courier is beside the player.
const GET_IN: &str = "wait world; wait 2s; ui hotkey hide_interface; seat pilot; wait 2s";
/// The nose goes up, so that the ship flies away over the landing field.
const RISE: &str = "ui look to 0 -40; wait 3s";

#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flight {
    /// E12: the origin of the picture moves while the ship flies on
    Origin,
    /// E13: the ship turns near a star, and the camera is in its cabin
    Cabin,
    /// E14: a cockpit, a station 5 km away and a planet 20,000 km away
    Depth,
}

/// The brightness of each block of each frame.
struct Film {
    frames: Vec<Vec<f32>>,
}

/// The mean brightness of each block of a frame, from 0 to 255.
fn blocks(frame: &[u8], width: usize) -> Vec<f32> {
    let columns = width / BLOCK;
    let row = width * 3;
    let rows = frame.len() / row / BLOCK;
    let mut sums = vec![0_u32; columns * rows];
    for (y, line) in frame.chunks_exact(row).take(rows * BLOCK).enumerate() {
        for (x, bytes) in line.chunks_exact(BLOCK * 3).enumerate() {
            let sum: u32 = bytes.iter().map(|byte| u32::from(*byte)).sum();
            sums[y / BLOCK * columns + x] += sum;
        }
    }
    let of = (BLOCK * BLOCK * 3) as f32;
    sums.into_iter().map(|sum| sum as f32 / of).collect()
}

/// The largest of `values` and its place.
fn largest(values: impl Iterator<Item = f32>) -> (f32, usize) {
    (values.enumerate()).fold(
        (0.0, 0),
        |most, (nth, value)| {
            if value > most.0 { (value, nth) } else { most }
        },
    )
}

impl Film {
    fn read(path: &Path) -> Result<Self, String> {
        let told = |error: std::io::Error| format!("{}: {error}", path.display());
        let mut file = BufReader::new(File::open(path).map_err(told)?);
        let mut frame = vec![0; WIDTH * HEIGHT * 3];
        let mut frames = Vec::new();
        loop {
            match file.read_exact(&mut frame) {
                Ok(()) => frames.push(blocks(&frame, WIDTH)),
                Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => break,
                Err(error) => return Err(told(error)),
            }
        }
        Ok(Self { frames })
    }

    /// How far the block `block` jumps in the frame `n` when it comes back in the next one. A
    /// block that only becomes brighter or darker does not jump.
    fn jump(&self, n: usize, block: usize) -> f32 {
        let around = n.checked_sub(1).zip(self.frames.get(n + 1));
        let Some((before, after)) = around else {
            return 0.0;
        };
        let now = self.frames[n][block];
        let (from, back) = (now - self.frames[before][block], now - after[block]);
        if from * back > 0.0 {
            from.abs().min(back.abs())
        } else {
            0.0
        }
    }

    /// The largest jump in the frame `n`, and its block.
    fn flash(&self, n: usize) -> (f32, usize) {
        let count = self.frames.get(n).map_or(0, Vec::len);
        largest((0..count).map(|block| self.jump(n, block)))
    }

    /// How far the frame `n` is from the same moment in `other`, and in which block. The films
    /// may be one frame apart.
    fn apart(&self, other: &Self, n: usize) -> (f32, usize) {
        let near = n.saturating_sub(1)..=n + 1;
        let near: Vec<&Vec<f32>> = near.filter_map(|n| other.frames.get(n)).collect();
        let away = |(block, now): (usize, &f32)| {
            let away = near.iter().map(|frame| (now - frame[block]).abs());
            away.reduce(f32::min).unwrap_or(0.0)
        };
        largest(self.frames[n].iter().enumerate().map(away))
    }

    /// The largest count of jumps of one block within a second from the frame `from` on, with
    /// the frame of the last one and the block.
    fn flicker(&self, from: usize) -> (usize, usize, usize) {
        let count = self.frames.first().map_or(0, Vec::len);
        let mut most = (0, 0, 0);
        for block in 0..count {
            let mut jumps = VecDeque::new();
            for n in from..self.frames.len() {
                if self.jump(n, block) <= UNSEEN {
                    continue;
                }
                jumps.push_back(n);
                while jumps.front().is_some_and(|first| first + FPS <= n) {
                    jumps.pop_front();
                }
                if jumps.len() > most.0 {
                    most = (jumps.len(), n, block);
                }
            }
        }
        most
    }

    /// How far a block is at most from the brightness that it has at the end, from the frame
    /// `from` on, with the frame and the block.
    fn unsettled(&self, from: usize) -> (f32, usize, usize) {
        let last = &self.frames[self.frames.len().saturating_sub(SETTLES)..];
        let count = last.first().map_or(0, Vec::len);
        let end = |block: usize| {
            let sum: f32 = last.iter().map(|frame| frame[block]).sum();
            sum / last.len() as f32
        };
        let end: Vec<f32> = (0..count).map(end).collect();
        let frames = self.frames.iter().enumerate().skip(from);
        frames.fold((0.0, from, 0), |most, (n, frame)| {
            let away = frame.iter().zip(&end).map(|(now, end)| (now - end).abs());
            let (away, block) = largest(away);
            if away > most.0 {
                (away, n, block)
            } else {
                most
            }
        })
    }
}

/// Where a block is in the picture.
fn place(block: usize) -> String {
    let columns = WIDTH / BLOCK;
    let [x, y] = [block % columns, block / columns].map(|at| at * BLOCK + BLOCK / 2);
    format!("at {x},{y}")
}

/// The camera in one frame (`KJK_CAMERA_CSV`).
#[derive(Clone, Copy)]
struct Seen {
    dt: f64,
    at: DVec3,
    ahead: DVec3,
}

/// The camera in the filmed frames of a run. A film gives each frame the same time, and the
/// frames before and after it take as long as they take.
fn filmed(text: &str) -> Vec<Seen> {
    let rows = text.lines().filter_map(|line| {
        let numbers: Vec<f64> = line
            .split(',')
            .map_while(|part| part.parse().ok())
            .collect();
        let [_, dt, x, y, z, fx, fy, fz, _] = numbers[..] else {
            return None;
        };
        let (at, ahead) = (DVec3::new(x, y, z), DVec3::new(fx, fy, fz));
        Some(Seen { dt, at, ahead })
    });
    let rows: Vec<Seen> = rows.collect();
    let of_film = |row: &Seen| (row.dt - 1.0 / FPS as f64).abs() < 0.0002;
    let runs = rows.chunk_by(|a, b| of_film(a) == of_film(b));
    let runs = runs.filter(|run| of_film(&run[0]));
    runs.max_by_key(|run| run.len()).unwrap_or(&[]).to_vec()
}

/// The frames in which the origin of the picture moved. The camera counts from the origin, so it
/// jumps there.
fn moves(camera: &[Seen]) -> Vec<usize> {
    let pairs = camera.windows(2).enumerate();
    let jumps = pairs.filter(|(_, pair)| pair[0].at.distance(pair[1].at) > FOLLOWS_M / 3.0);
    jumps.map(|(n, _)| n + 1).collect()
}

fn turned_deg(pair: &[Seen]) -> f64 {
    let (from, to) = (pair[0].ahead, pair[1].ahead);
    from.cross(to).length().atan2(from.dot(to)).to_degrees()
}

/// The sound at the end of a run: the largest jump of the loudness between two windows, and the
/// largest step between two samples.
fn sound(wav: &[u8], seconds: f64) -> Result<[f32; 2], String> {
    // `audio::wav` writes a header of 44 bytes and then stereo samples of 16 bits.
    let header = wav.get(..44).ok_or("the sound has no header")?;
    let rate = u32::from_le_bytes([header[24], header[25], header[26], header[27]]);
    let samples = wav[44..].chunks_exact(4);
    let samples: Vec<f32> = samples
        .map(|both| {
            let [left, right] = [[both[0], both[1]], [both[2], both[3]]].map(i16::from_le_bytes);
            (f32::from(left) + f32::from(right)) / 65_536.0
        })
        .collect();
    let first = (samples.len()).saturating_sub((seconds * f64::from(rate)) as usize);
    let samples = &samples[first..];
    let window = ((WINDOW_S * f64::from(rate)) as usize).max(1);
    let loud = samples.chunks_exact(window).map(|part| {
        let sum: f32 = part.iter().map(|sample| sample * sample).sum();
        (sum / window as f32).sqrt()
    });
    let loud: Vec<f32> = loud.collect();
    if loud.iter().all(|loud| *loud == 0.0) {
        return Err("the run made no sound".into());
    }
    let step = |values: &[f32]| largest(values.windows(2).map(|two| (two[1] - two[0]).abs())).0;
    Ok([step(&loud), step(samples)])
}

/// One run of the game with a film.
struct Run {
    film: Film,
    camera: Vec<Seen>,
    folder: PathBuf,
}

impl Run {
    /// Plays the console commands `cmds`, which make the film `film` and the dump `film`.
    fn play(cmds: &str, env: &[(&str, &str)], profile: Option<&Path>) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        let camera = std::env::temp_dir().join(format!("kjk-camera-{}.csv", std::process::id()));
        let mut command = Command::new(exe);
        if let Some(profile) = profile {
            command.arg("--profile").arg(profile);
        }
        command
            .args(["--size", &format!("{WIDTH}x{HEIGHT}")])
            // An ally of a name that nobody has asks for the plain stage.
            .args(["play", "--stage", space_arena::NAME, "--ally", "nobody"])
            .args(["--headless", "--cmds", cmds])
            .env("KJK_CAMERA_CSV", &camera)
            .envs(env.iter().copied());
        let output = command.output().map_err(|error| error.to_string())?;
        let mut log = String::from_utf8_lossy(&output.stdout).into_owned();
        log.push_str(&String::from_utf8_lossy(&output.stderr));
        let trace = std::fs::read_to_string(&camera).unwrap_or_default();
        let _ = std::fs::remove_file(&camera);
        let folder = crate::run_folder::run_folder(&log).ok_or("the game named no run folder")?;
        if !output.status.success() {
            return Err(format!("{} ({})", folder.display(), output.status));
        }
        Ok(Self {
            film: Film::read(&folder.join("film.rgb"))?,
            camera: filmed(&trace),
            folder,
        })
    }

    fn dump(&self) -> Result<Value, String> {
        let path = self.folder.join("film.json");
        let bytes = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))
    }

    /// Writes the frame `n` with the one before it and the one after it as a picture, for a
    /// person who wants to see what the numbers mean.
    fn picture(&self, name: &str, n: usize) -> Result<(), String> {
        let told = |error: std::io::Error| format!("{}: {error}", self.folder.display());
        let size = WIDTH * HEIGHT * 3;
        let mut file = File::open(self.folder.join("film.rgb")).map_err(told)?;
        let last = self.film.frames.len().saturating_sub(3);
        let first = n.saturating_sub(1).min(last);
        file.seek(SeekFrom::Start((first * size) as u64))
            .map_err(told)?;
        let mut bytes = vec![0; size * 3];
        file.read_exact(&mut bytes).map_err(told)?;
        let [width, height] = [WIDTH as u32, HEIGHT as u32 * 3];
        let picture = image::RgbImage::from_raw(width, height, bytes).expect("three frames");
        let path = self.folder.join(format!("{name}.png"));
        (picture.save(&path)).map_err(|error| format!("{}: {error}", path.display()))?;
        outln!("    the picture is {}", path.display());
        Ok(())
    }

    /// Deletes the film, which is several hundred megabytes, unless it is to be kept.
    fn close(self, keep: bool) {
        if !keep {
            let _ = std::fs::remove_file(self.folder.join("film.rgb"));
        }
    }
}

/// E12. Two films of one flight are compared for each kind of anti-aliasing. The origin moves
/// often in the first one and never in the second one.
fn origin(report: &mut Report, aa: &[String], keep: bool) -> Result<Value, String> {
    let ticks = sim::TickRate::default().hz() * 15;
    let frames = 12 * FPS;
    let flight = |more: &str| {
        // The camera looks back over the ship at the pad and the station.
        format!(
            "{GET_IN}; {RISE}; seat camera orbit 150 10 1; tick {ticks}; wait 10f; \
             roll film {FPS}fps; tick run; ui key hold forward;{more} wait {frames}f; cut; \
             dump film; quit"
        )
    };
    let pair = |cmds: &str, aa: &str| {
        // Ray-traced light needs one of the filters that use the frames before.
        let rays = if aa.parse::<u8>().is_ok() {
            "off"
        } else {
            "on"
        };
        let run = |follows: f64| {
            let follows = follows.to_string();
            let env = [("KJK_AA", aa), ("KJK_RAYS", rays)];
            let env = [env[0], env[1], ("KJK_ORIGIN_FOLLOWS_M", follows.as_str())];
            Run::play(cmds, &env, None)
        };
        Ok::<_, String>([run(FOLLOWS_M)?, run(NEVER_M)?])
    };
    let mut rows = Vec::new();
    for aa in aa {
        let [moved, still] = pair(&flight(" ui key hold attack;"), aa)?;
        let (at, none) = (moves(&moved.camera), moves(&still.camera));
        report.check(
            at.len() >= LEAST_MOVES && none.is_empty(),
            format!(
                "{aa}: the origin moved {} times in one film and {} times in the other",
                at.len(),
                none.len()
            ),
        );
        let frames = moved.film.frames.len().min(still.film.frames.len());
        let near = |n: usize, after: usize| at.iter().any(|m| n + 2 >= *m && n <= m + after);
        let worst = |of: &mut dyn Iterator<Item = (usize, (f32, usize))>| {
            of.fold(
                (0.0, 0, 0),
                |most: (f32, usize, usize), (n, (value, block))| {
                    if value > most.0 {
                        (value, n, block)
                    } else {
                        most
                    }
                },
            )
        };
        let flash = worst(
            &mut (0..frames)
                .filter(|n| near(*n, 3))
                .map(|n| (n, moved.film.flash(n))),
        );
        let usual = worst(&mut (0..frames).map(|n| (n, still.film.flash(n))));
        report.check(
            flash.0 <= UNSEEN.max(usual.0 * LARGER),
            format!(
                "{aa}: no flash at a move: {:.1} of 255 in frame {} {}, and {:.1} without moves",
                flash.0,
                flash.1,
                place(flash.2),
                usual.0
            ),
        );
        let apart = |is_near: bool| {
            worst(
                &mut (0..frames)
                    .filter(|n| near(*n, GHOST_FRAMES) == is_near)
                    .map(|n| (n, moved.film.apart(&still.film, n))),
            )
        };
        let (ghost, else_where) = (apart(true), apart(false));
        report.check(
            ghost.0 <= UNSEEN.max(else_where.0 * LARGER),
            format!(
                "{aa}: no ghost after a move: the films differ by {:.1} of 255 in frame {} {}, \
                 and by {:.1} far from the moves",
                ghost.0,
                ghost.1,
                place(ghost.2),
                else_where.0
            ),
        );
        moved.picture("flash", flash.1)?;
        moved.picture("ghost", ghost.1)?;
        still.picture("ghost", ghost.1)?;
        rows.push(json!({
            "aa": aa, "moves": at.len(), "flash": flash.0, "flash_without": usual.0,
            "ghost": ghost.0, "ghost_elsewhere": else_where.0,
        }));
        moved.close(keep);
        still.close(keep);
    }
    // The guns are so loud that they would hide a jump in the sound of the engines.
    let runs = pair(&flight(""), "1")?;
    let heard = |run: &Run| {
        let path = run.folder.join("audio.wav");
        let bytes = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        sound(&bytes, frames as f64 / FPS as f64)
    };
    let [moved, still] = [heard(&runs[0])?, heard(&runs[1])?];
    let limits = [UNHEARD_JUMP, UNHEARD_STEP];
    let same = (0..2).all(|nth| moved[nth] <= limits[nth].max(still[nth] * LARGER));
    report.check(
        same,
        format!(
            "no sound jumps at a move: the loudness by {:.3} and a sample by {:.3}, and {:.3} \
             and {:.3} without moves",
            moved[0], moved[1], still[0], still[1]
        ),
    );
    runs.into_iter().for_each(|run| run.close(keep));
    Ok(json!({ "films": rows, "sound": moved, "sound_without": still }))
}

/// The direction `way` as the yaw and the pitch of a view, in degrees. The pitch of a view that
/// looks up is below 0.
fn angles(way: DVec3) -> [f64; 2] {
    let level = way.truncate().length();
    [way.y.atan2(way.x), -way.z.atan2(level)].map(f64::to_degrees)
}

/// Where the place `to` is, seen from the station beside the stage, in metres along the axes of
/// the stage.
fn seen_from_stage(universe: &space_api::UniverseCatalog, to: InternId) -> Result<DVec3, String> {
    let of = |id| {
        universe
            .place_mm(id, 0)
            .ok_or("the records have no Halvane")
    };
    let (from, to) = (of(space_arena::beside())?, of(to)?);
    let way: [f64; 3] = std::array::from_fn(|axis| (to[axis] - from[axis]) as f64 / 1_000.0);
    let stage = DQuat::from_array(space_arena::frame(kjk_game::own_host::PAD).rot.unit());
    Ok(stage.inverse() * DVec3::from_array(way))
}

fn universe(game: Game) -> Result<std::sync::Arc<space_api::UniverseCatalog>, String> {
    Ok(kjk_game::installs::open(&discover(), game)?.universe())
}

/// E13. The ship turns by 60 degrees, and the light of the star comes in through the windows.
fn cabin(report: &mut Report, game: Game, keep: bool) -> Result<Value, String> {
    let star = InternId::of("kjk.space:body/halvane_sun");
    let universe = universe(game)?;
    let [yaw, pitch] = angles(seen_from_stage(&universe, star)?);
    let begin = yaw + 75.0;
    let cmds = format!(
        "{GET_IN}; {RISE}; ui key hold forward; wait 4s; ui key up forward; \
         ui look to {begin:.1} {pitch:.1}; wait 10s; seat camera cockpit; wait 1s; \
         roll film {FPS}fps; ui look 60 0; wait {}f; cut; dump film; quit",
        6 * FPS
    );
    let run = Run::play(&cmds, &[("KJK_AA", "taa"), ("KJK_RAYS", "on")], None)?;
    let turns: Vec<f64> = run.camera.windows(2).map(turned_deg).collect();
    let turned: f64 = turns.iter().sum();
    let stopped = turns.iter().rposition(|deg| *deg > STILL_DEG);
    let stopped = stopped.map_or(0, |n| n + 1);
    let from = stopped + SETTLES;
    let frames = run.film.frames.len();
    let is_long = turned >= LEAST_TURN_DEG && from + 2 * SETTLES <= frames;
    report.check(
        is_long,
        format!("the ship turned by {turned:.0} degrees until frame {stopped} of {frames}"),
    );
    if !is_long {
        run.close(keep);
        return Ok(json!({ "turned_deg": turned, "stopped": stopped, "frames": frames }));
    }
    let (away, n, block) = run.film.unsettled(from);
    report.check(
        away <= SETTLED,
        format!(
            "the light settles in 0.5 s: later a block is at most {away:.1} of 255 from its last \
             brightness, in frame {n} {}",
            place(block)
        ),
    );
    let (jumps, last, where_) = run.film.flicker(from);
    report.check(
        jumps < FLICKERS,
        format!(
            "the light does not flicker: a block jumps at most {jumps} times in a second, in \
             frame {last} {}",
            place(where_)
        ),
    );
    run.picture("settles", n)?;
    run.picture("flicker", last)?;
    run.close(keep);
    Ok(json!({
        "turned_deg": turned, "stopped": stopped, "frames": frames, "unsettled": away,
        "jumps": jumps,
    }))
}

/// A profile whose only mod moves the station away from its planet, so that the planet is
/// `PLANET_KM` away. It is written into a folder of its own.
fn far_planet(game: Game) -> Result<PathBuf, String> {
    let folder = std::env::temp_dir().join(format!("kjk-far-planet-{}", std::process::id()));
    let records = folder.join("far-planet/records");
    std::fs::create_dir_all(&records).map_err(|error| error.to_string())?;
    let key = game.key();
    let files = [
        (
            folder.join("profile.toml"),
            format!(
                "schema_version = 1\nname = \"Far planet\"\ngame = \"{key}\"\n\n[[layers]]\n\
                 name = \"game\"\nkind = \"install\"\n\n[[layers]]\nname = \"far-planet\"\n\
                 kind = \"mod_folder\"\npath = \"far-planet\"\n"
            ),
        ),
        (
            folder.join("far-planet/mod.toml"),
            format!(
                "[mod]\nid = \"far-planet\"\nname = \"Far planet\"\nversion = \"0.1.0\"\n\
                 game = \"{key}\"\ntier = 1\nengine_api = \"0.1\"\n\
                 description = \"The planet is further away from the station.\"\n\n\
                 [capabilities]\nrecords = true\n"
            ),
        ),
        (
            records.join("station.rec.toml"),
            format!(
                "schema = 1\nrecord = \"{STATION}\"\n\n[fields]\norbit = {{ radius_km = \
                 {PLANET_KM:.1}, period_days = 0.32, phase_deg = 57, tilt_deg = 30, \
                 node_deg = 119 }}\n"
            ),
        ),
    ];
    for (path, text) in files {
        std::fs::write(&path, text).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(folder)
}

/// E14. The ship flies to a place 5 km away from the station, on the side away from the planet,
/// and looks back. The station is then in front of the planet.
fn depth(report: &mut Report, game: Game, keep: bool) -> Result<Value, String> {
    let universe = universe(game)?;
    let planet = seen_from_stage(&universe, InternId::of(PLANET))?.normalize();
    let station = space_arena::crafts()[1].at;
    let to = DVec3::from_array(station) - planet * 5_000.0;
    // Where the ship is after it rose for four seconds. Its top speed is 180 m/s, and it needs
    // five seconds to get there and four to stop.
    let from = DVec3::new(200.0, 0.0, 165.0);
    let [yaw, pitch] = angles(to - from);
    let seconds = (to - from).length() / 180.0 - 1.0;
    let [back, down] = angles(planet);
    let cmds = format!(
        "{GET_IN}; {RISE}; ui key hold forward; wait 4s; ui look to {yaw:.1} {pitch:.1}; \
         wait {seconds:.0}s; ui key up forward; wait 5s; ui look to {back:.1} {down:.1}; \
         wait 10s; seat camera cockpit; wait 1s; roll film {FPS}fps; ui key hold left; \
         wait {}f; cut; dump film; quit",
        6 * FPS
    );
    let folder = far_planet(game)?;
    let profile = folder.join("profile.toml");
    let run = Run::play(&cmds, &[("KJK_AA", "taa")], Some(&profile));
    let _ = std::fs::remove_dir_all(&folder);
    let run = run?;
    let vehicles = run.dump()?["facts"]["vehicles"].clone();
    let at = |craft: &Value| {
        let at: Vec<f64> = craft["at"]
            .as_array()?
            .iter()
            .filter_map(Value::as_f64)
            .collect();
        <[f64; 3]>::try_from(at).ok().map(DVec3::from_array)
    };
    let crafts = vehicles["crafts"].as_array().cloned().unwrap_or_default();
    let own = &vehicles["seated"]["vehicle"];
    let ship = crafts.iter().find(|craft| craft["id"] == *own).and_then(at);
    let others = crafts
        .iter()
        .filter(|craft| craft["id"] != *own)
        .filter_map(at);
    let away = ship.and_then(|ship| others.map(|at| at.distance(ship)).reduce(f64::min));
    report.check(
        away.is_some_and(|away| (STATION_M[0]..=STATION_M[1]).contains(&away)),
        format!(
            "the station is {:.0} m away, and the planet {PLANET_KM:.0} km",
            away.unwrap_or(f64::NAN)
        ),
    );
    let (jumps, n, block) = run.film.flicker(0);
    report.check(
        jumps < FLICKERS,
        format!(
            "no surfaces flicker: a block jumps at most {jumps} times in a second, in frame {n} {}",
            place(block)
        ),
    );
    run.picture("flicker", n)?;
    run.close(keep);
    Ok(json!({ "station_m": away, "planet_km": PLANET_KM, "jumps": jumps }))
}

/// Films `flight` and says whether its film is good. `aa` are the kinds of anti-aliasing for
/// [`Flight::Origin`], and `keep` keeps the films.
pub fn space_pictures(flight: Flight, aa: &[String], keep: bool) -> ExitCode {
    let mut report = Report::default();
    let game = kjk_game::installs::game_of_module_for(&discover(), space_arena::NAME, None);
    let facts = match flight {
        Flight::Origin => origin(&mut report, aa, keep),
        Flight::Cabin => cabin(&mut report, game, keep),
        Flight::Depth => depth(&mut report, game, keep),
    };
    let facts = facts.unwrap_or_else(|why| {
        report.check(false, why);
        json!({})
    });
    report.finish(json!({ "flight": format!("{flight:?}"), "facts": facts }))
}

/// The judges on films and sounds that are made up here. They need no game and no graphics card.
pub fn probes() -> sim::probe::Checks {
    let check = |name, is_right, says| (name, sim::probe::check(is_right, says));
    // A picture of two blocks. The first one becomes brighter by one step in each frame.
    let film = |second: &dyn Fn(usize) -> f32| Film {
        frames: (0..120).map(|n| vec![n as f32, second(n)]).collect(),
    };
    let steady = film(&|_| 50.0);
    let flash = film(&|n| if n == 40 { 80.0 } else { 50.0 });
    let ghost = film(&|n| if (40..48).contains(&n) { 70.0 } else { 50.0 });
    let flicker = film(&|n| if n % 2 == 0 { 50.0 } else { 60.0 });
    let settling = film(&|n| 50.0 + 100.0 * 0.9_f32.powi(n as i32));
    let mut frame = vec![0; 16 * 16 * 3];
    for y in 8..16 {
        frame[(y * 16 + 8) * 3..(y * 16 + 16) * 3].fill(200);
    }
    let row = |n: usize, dt: f64, x: f64| format!("{n},{dt},{x},0,0,1,0,0,60\n");
    let mut trace = String::from("t,dt,x,y,z,fx,fy,fz,fov\n");
    trace += &row(0, 0.004, 900.0);
    for n in 1..100 {
        trace += &row(n, 0.0167, (n * 3 % 150) as f64);
    }
    trace += &row(100, 0.004, 0.0);
    let camera = filmed(&trace);
    let wav = |sample: &dyn Fn(usize) -> i16| {
        let mut bytes = vec![0; 44];
        bytes[24..28].copy_from_slice(&48_000_u32.to_le_bytes());
        for n in 0..48_000 {
            let sample = sample(n).to_le_bytes();
            bytes.extend([sample, sample].concat());
        }
        sound(&bytes, 1.0)
    };
    let hum = |n: usize| ((n as f32 / 40.0).sin() * 3_000.0) as i16;
    let [quiet, loud] = [
        wav(&hum),
        wav(&|n| if n < 24_000 { hum(n) } else { 4 * hum(n) }),
    ];
    let louder =
        matches!((&quiet, &loud), (Ok(a), Ok(b)) if a[0] < UNHEARD_JUMP && b[0] > UNHEARD_JUMP);
    vec![
        check(
            "a frame is judged by its blocks",
            blocks(&frame, 16) == [0.0, 0.0, 0.0, 200.0],
            format!("{:?}", blocks(&frame, 16)),
        ),
        check(
            "a flash for one frame is found, and a slow change is none",
            flash.flash(40) == (30.0, 1) && steady.flash(40).0 == 0.0,
            format!("{:?} and {:?}", flash.flash(40), steady.flash(40)),
        ),
        check(
            "a ghost is found beside the other film of the flight",
            ghost.apart(&steady, 43) == (20.0, 1) && steady.apart(&steady, 43).0 == 0.0,
            format!("{:?}", ghost.apart(&steady, 43)),
        ),
        check(
            "a block that jumps again and again flickers, and one flash does not",
            flicker.flicker(0).0 >= FLICKERS && flash.flicker(0).0 == 1,
            format!("{:?} and {:?}", flicker.flicker(0), flash.flicker(0)),
        ),
        check(
            "light that settles slowly is found",
            settling.unsettled(10).0 > SETTLED,
            format!("{:?}", settling.unsettled(10)),
        ),
        check(
            "only filmed frames count, and a move of the origin is a jump of the camera",
            camera.len() == 99 && moves(&camera) == [49],
            format!("{} frames, moves in {:?}", camera.len(), moves(&camera)),
        ),
        check(
            "a sound that becomes louder at once is found",
            louder,
            format!("{quiet:?} and {loud:?}"),
        ),
    ]
}
