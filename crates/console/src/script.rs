//! The command language: commands separated by `;` or new lines, each a verb
//! and its arguments.

use std::fmt;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Waits for a duration of wall time or a number of rendered frames.
    Wait(WaitFor),
    /// Captures the rendered frame to `<name>.png` in the run folder.
    Screenshot(String),
    /// Captures an image the run names (`Captures`) to `<name>.png` in the
    /// run folder, at the image's own size: `screenshot NAME screen` is the
    /// UI catalogue's virtual screen alone, without the device around it.
    ScreenshotOf(String, String),
    /// Captures every rendered frame for a duration of wall time to
    /// `<name>.rgb` (raw RGB, one frame after another), with `<name>.txt`
    /// giving their size (`1280x720`), then each frame's ms since the first:
    /// what a video of them is timed by.
    Film(String, Duration),
    /// A film on its own clock (`film 80s NAME 30fps`): the game's time
    /// moves exactly one frame's share of a second for each frame it
    /// renders, and every frame is recorded, however long each takes to
    /// draw. Its frames are `frames` in all, `fps` a second, and the film
    /// clock (`Timeline`) is 0 at its first.
    FilmFrames {
        name: String,
        frames: u32,
        fps: u32,
    },
    /// A film on its own clock that rolls while the script goes on (`roll
    /// NAME 60fps`): from the next frame on, the game's time moves exactly
    /// 1/`fps` of a second for each frame it renders, and every frame is
    /// recorded to `<name>.rgb`, as `FilmFrames` records them. The commands
    /// after it run meanwhile, so a script can press buttons on film and
    /// count its time in frames (`wait 30f` is half a second at 60fps).
    /// It finishes at once.
    Roll {
        name: String,
        fps: u32,
    },
    /// Ends a `roll`: the game's time runs with the clock again, and the
    /// command finishes once every frame rolled is written, with
    /// `<name>.txt` as a film's.
    Cut,
    /// Moves the camera along a path on the film clock (`path FILE`), or
    /// lets it go (`path off`).
    Path(Option<crate::path::CameraPath>),
    /// Sets how hard it rains on the film clock, going from one intensity to
    /// another over a time (`rain 0 1 30 8`: from 0 to 1 over 30 s, 8 s in),
    /// or hands the rain back to the weather (`rain off`).
    Rain(Option<crate::rain::RainRamp>),
    /// Starts a lightning flash (`lightning 2`, clip 1 to 3), with its
    /// light that many metres off the controlled character along X and Y
    /// (`lightning 2 4 -6`), in an area that has lightning: now, or at a
    /// time on the film clock (`lightning 2 4 -6 5.5`).
    Lightning(crate::LightningStrike),
    /// Writes the runtime's state to `<name>.json` in the run folder.
    Dump(String),
    /// Puts the camera at a point (game space, metres) looking along a yaw
    /// (degrees about Z from +X) and pitch (degrees, up positive), with an
    /// optional vertical field of view (degrees).
    Camera(CameraPose),
    /// Moves the area's first sun to the way toward it (game space).
    Sun([f32; 3]),
    /// Freezes animation time (scrolling textures, flip-books) at a number
    /// of seconds, or lets it run again (`anim run`), so shots repeat.
    Anim(Option<f32>),
    Tick(Option<u64>),
    /// Waits until a state the runtime publishes is true (`wait world`: no
    /// module is loading and the scene is up; `wait loading`: one is;
    /// `wait arrived`: the world has reached an `anim` time).
    Until(String),
    /// Waits until a JSON pointer inside `DumpFacts` satisfies `op value`
    /// (`await /rtwp/round/in_combat == true 10s`), up to `limit` (default 30 s).
    /// The run fails after that. With `or ui …` at the end it goes on instead, and
    /// this `ui` command comes next (`await /net/seat >= 0 4s or ui keys up KeyW`).
    Await {
        pointer: String,
        op: golden::expect::Op,
        value: serde_json::Value,
        limit: Duration,
        /// The words of the `ui` command after `or`.
        otherwise: Option<Vec<String>>,
    },
    /// Installs a module, arriving at a door or waypoint (or its entry),
    /// and finishes when the world is up in it (`module`), or as soon as
    /// the game takes the request (`travel`: what follows sees the loading
    /// screen).
    Module {
        module: String,
        arrival: Option<String>,
        wait: bool,
    },
    /// A request to the game's screens (`ui open inventory`, `ui press
    /// BTN_OK`, `ui nav down`, `ui type 127.0.0.1`), handed over at once.
    Ui(Vec<String>),
    /// A visual effect for the view to play, as a script's would be (`vfx
    /// 2007 end_trask 9`: `visualeffects.2da` row, the creature's tag,
    /// seconds it lasts, a beam's source's tag), handed over at once.
    Vfx(Vec<String>),
    /// A line for the console's table of commands (`crates/commands`):
    /// every verb this parser does not know, such as `god`, `spawn
    /// g_sithtroop01` or `arena clear`. It is handed over at once, and the
    /// game runs it against the table. The launcher checks it against the
    /// table before the run starts.
    Line(String),
    /// A level editor command (`edit select TAG`, `edit move X Y Z`, `edit
    /// save`; `docs/LEVEL-EDIT.md`), handed over at once. Only
    /// `parse_with_edits` makes it, for a run that reads `EditRequests`.
    Edit(Vec<String>),
    /// Makes `<name>.mp4` of the screenshots `<name>-0000.png` on, with
    /// the run's sound (`audio.wav`, on the game's clock) from their first
    /// moment, when the run has one. `record` and `clip` end with it.
    Video(Video),
    /// Starts a clip: the game's time now is its start, and every
    /// screenshot until its video notes the game's time it shows.
    Clip,
    /// Waits until the game's time is this many ms past the clip's start.
    ClipAt(f64),
    /// Resizes a headless run's frame to a width and a height in pixels
    /// (`size 1920 1080`), as a player resizing the game's window would.
    /// `size 0 0` shows the run as a minimized window shows it: every camera
    /// drawing the frame is sized 0 by 0, and the frame keeps its image.
    Size(u32, u32),
    /// Toggles or sets the network telemetry overlay (`net_graph`, `net_graph on|off`).
    NetGraph(Option<bool>),
    /// Ends the run with success.
    Quit,
    /// Panics, to prove what a crash leaves in the run's folder.
    Crash,
}

/// A video of `frames` screenshots.
#[derive(Debug, Clone, PartialEq)]
pub struct Video {
    pub name: String,
    pub frames: Frames,
}

/// When a video's frames are, in the game's time.
#[derive(Debug, Clone, PartialEq)]
pub enum Frames {
    /// `count` frames `fps` a second from `from` seconds (`record`).
    Even { from: f32, fps: u32, count: u32 },
    /// The clip's screenshots, each at the game's time it showed (ms;
    /// filled in when the clip ends).
    Clipped(Vec<f64>),
}

const RECORD_USAGE: &str = "record takes a name, from and to (seconds of game time) and fps";
/// `record`'s frames a second when it names none.
const RECORD_FPS: u32 = 30;
const CLIP_USAGE: &str = "clip takes a name, seconds of game time and fps";
/// `clip`'s frames a second when it names none: about what a headless run
/// captures while the game runs.
const CLIP_FPS: u32 = 12;

const RAIN_USAGE: &str =
    "rain takes from, to, seconds and a start in seconds (rain 0 1 30 8), or off";
const LIGHTNING_USAGE: &str = "lightning takes a flash clip from 1 to 3, metres along X and Y off the character, and a time on the film clock in seconds";
const SUN_USAGE: &str = "sun takes three numbers: the way toward the sun in game space (sun -0.1 -1 0.2)";
const CAMERA_USAGE: &str = "camera takes five or six numbers: x y z yaw pitch [fov]";
const SIZE_USAGE: &str =
    "size takes a width and a height in pixels, each from 1 to 8192, or 0 0 for a minimized window";

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    pub position: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// Vertical field of view in degrees; `None` keeps the current one.
    pub fov: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WaitFor {
    Time(Duration),
    Frames(u32),
}

impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Command::Wait(WaitFor::Time(duration)) => write!(f, "wait {}ms", duration.as_millis()),
            Command::Wait(WaitFor::Frames(frames)) => write!(f, "wait {frames}f"),
            Command::Screenshot(name) => write!(f, "screenshot {name}"),
            Command::ScreenshotOf(name, of) => write!(f, "screenshot {name} {of}"),
            Command::Film(name, duration) => {
                write!(f, "film {}ms {name}", duration.as_millis())
            }
            Command::FilmFrames { name, frames, fps } => {
                write!(f, "film {frames} frames at {fps} fps {name}")
            }
            Command::Roll { name, fps } => write!(f, "roll {name} {fps}fps"),
            Command::Cut => f.write_str("cut"),
            Command::Path(Some(path)) => {
                write!(
                    f,
                    "path of {} keys over {} s",
                    path.keys().len(),
                    path.length()
                )
            }
            Command::Path(None) => f.write_str("path off"),
            Command::Rain(Some(ramp)) => write!(
                f,
                "rain {} {} {} {}",
                ramp.from, ramp.to, ramp.seconds, ramp.start
            ),
            Command::Rain(None) => f.write_str("rain off"),
            Command::Lightning(strike) => write!(
                f,
                "lightning {} {} {} {}",
                strike.clip, strike.aside[0], strike.aside[1], strike.at
            ),
            Command::Dump(name) => write!(f, "dump {name}"),
            Command::Sun([x, y, z]) => write!(f, "sun {x} {y} {z}"),
            Command::Camera(pose) => {
                write!(
                    f,
                    "camera {} {} {} {} {}",
                    pose.position[0], pose.position[1], pose.position[2], pose.yaw, pose.pitch
                )?;
                match pose.fov {
                    Some(fov) => write!(f, " {fov}"),
                    None => Ok(()),
                }
            }
            Command::Anim(Some(seconds)) => write!(f, "anim {seconds}"),
            Command::Anim(None) => f.write_str("anim run"),
            Command::Tick(Some(tick)) => write!(f, "tick {tick}"),
            Command::Tick(None) => f.write_str("tick run"),
            Command::Until(state) => write!(f, "wait {state}"),
            Command::Await {
                pointer,
                op,
                value,
                limit,
                otherwise,
            } => {
                let (op, ms) = (op.symbol(), limit.as_millis());
                write!(f, "await {pointer} {op} {value} {ms}ms")?;
                match otherwise {
                    Some(words) => write!(f, " or ui {}", words.join(" ")),
                    None => Ok(()),
                }
            }
            Command::Module {
                module,
                arrival,
                wait,
            } => {
                let verb = if *wait { "module" } else { "travel" };
                write!(f, "{verb} {module}")?;
                match arrival {
                    Some(arrival) => write!(f, " {arrival}"),
                    None => Ok(()),
                }
            }
            Command::Ui(words) => write!(f, "ui {}", words.join(" ")),
            Command::Vfx(words) => write!(f, "vfx {}", words.join(" ")),
            Command::Line(line) => f.write_str(line),
            Command::Edit(words) => {
                // A word with a space in it is shown in quotes, as it was
                // written.
                let shown: Vec<String> = (words.iter())
                    .map(|word| {
                        if word.is_empty() || word.contains(char::is_whitespace) {
                            format!("\"{word}\"")
                        } else {
                            word.clone()
                        }
                    })
                    .collect();
                write!(f, "edit {}", shown.join(" "))
            }
            Command::Video(Video {
                name,
                frames: Frames::Even { from, fps, count },
            }) => write!(
                f,
                "video {name} ({count} frames at {fps} fps from {from} s)"
            ),
            Command::Video(Video {
                name,
                frames: Frames::Clipped(_),
            }) => write!(f, "video {name} (clipped)"),
            Command::Clip => f.write_str("clip"),
            Command::ClipAt(ms) => write!(f, "clip at {ms} ms"),
            Command::Size(width, height) => write!(f, "size {width} {height}"),
            Command::NetGraph(None) => f.write_str("net_graph"),
            Command::NetGraph(Some(true)) => f.write_str("net_graph on"),
            Command::NetGraph(Some(false)) => f.write_str("net_graph off"),
            Command::Quit => f.write_str("quit"),
            Command::Crash => f.write_str("crash"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// 1-based position of the command in the script.
    pub index: usize,
    pub text: String,
    pub reason: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "command {} ({:?}): {}",
            self.index, self.text, self.reason
        )
    }
}

impl std::error::Error for ParseError {}

/// A script's commands: its text cut at each `;` and each line's end that
/// is not inside double quotes, so a conversation's line can hold a `;`.
///
/// A quote that is opened and not closed is an error, which names the
/// command it is in. Without the error the rest of the script became
/// part of that command, and a `quit` after it never ran. A quoted part
/// cannot hold a double quote itself.
fn commands_of(script: &str) -> Result<Vec<&str>, ParseError> {
    let mut pieces = Vec::new();
    let (mut start, mut quoted) = (0, false);
    for (at, c) in script.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' | '\n' if !quoted => {
                pieces.push(&script[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    let last = script[start..].trim();
    let mut commands: Vec<&str> = (pieces.into_iter())
        .map(str::trim)
        .filter(|piece| !piece.is_empty())
        .collect();
    if quoted {
        return Err(ParseError {
            index: commands.len() + 1,
            // The command's first line: the rest of the script is not its
            // own.
            text: last.lines().next().unwrap_or(last).to_string(),
            reason: "a double quote is opened and not closed".to_string(),
        });
    }
    if !last.is_empty() {
        commands.push(last);
    }
    Ok(commands)
}

/// An `edit` command's words. A part between double quotes is one word,
/// spaces and all, as the level editor's agent link reads a line
/// (`level_editor::agent`): `edit conversation NAME replies line 2 "Who
/// are you?" "Leave me."` gives two replies, not five. `""` is an empty
/// word.
fn edit_words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    words.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        words.push(word);
    }
    words
}

/// Parses a whole script. Names default to a counter per verb so that two
/// screenshots in one script never overwrite each other.
///
/// An `edit` line is not one of the script's verbs here. It is handed to
/// the console's table of commands (`Command::Line`), which has no `edit`,
/// so the launcher's check of the script refuses it. A run of the game has
/// nothing that reads edit requests, and an `edit` line used to be taken
/// and then do nothing.
pub fn parse(script: &str) -> Result<Vec<Command>, ParseError> {
    parse_script(script, false)
}

/// `parse`, for a run that reads the edit requests (`EditRequests`), such
/// as kjk Studio's from milestone M4 of its port. An `edit` line is then a
/// level editor command (`Command::Edit`).
pub fn parse_with_edits(script: &str) -> Result<Vec<Command>, ParseError> {
    parse_script(script, true)
}

fn parse_script(script: &str, edits: bool) -> Result<Vec<Command>, ParseError> {
    let mut commands = Vec::new();
    let (mut screenshots, mut dumps, mut films) = (0, 0, 0);
    // The `roll` not yet cut, for its error: a script never ends, quits or
    // rolls again with a film still rolling, as its frames would never all
    // be written.
    let mut rolling: Option<ParseError> = None;
    let pieces = commands_of(script)?;
    for (index, text) in pieces.into_iter().enumerate() {
        let error = |reason: &str| ParseError {
            index: index + 1,
            text: text.to_string(),
            reason: reason.to_string(),
        };
        let mut words = text.split_whitespace();
        let verb = words.next().expect("pieces are not empty");
        let args: Vec<&str> = words.collect();
        let command = match (verb, args.as_slice()) {
            ("wait", [amount]) => match wait_for(amount) {
                Some(wait) => Command::Wait(wait),
                None if amount.chars().all(|c| c.is_ascii_lowercase() || c == '_') => {
                    Command::Until(amount.to_string())
                }
                None => {
                    return Err(error(
                        "expected a duration like 2s or 500ms, frames like 30f, or a state like world",
                    ));
                }
            },
            ("module" | "travel", [module, rest @ ..]) if rest.len() <= 1 => Command::Module {
                module: module.to_ascii_lowercase(),
                arrival: rest.first().map(|arrival| arrival.to_ascii_lowercase()),
                wait: verb == "module",
            },
            ("module" | "travel", _) => {
                return Err(error(&format!("{verb} takes a module and an arrival tag")));
            }
            ("wait", _) => return Err(error("wait takes one argument")),
            ("await", rest) => parse_await(rest).map_err(|reason| error(&reason))?,
            ("screenshot", []) => {
                screenshots += 1;
                Command::Screenshot(format!("screenshot-{screenshots}"))
            }
            ("screenshot", [name]) => Command::Screenshot(
                file_stem(name).ok_or_else(|| error("names use letters, digits, '-' and '_'"))?,
            ),
            ("screenshot", [name, of]) => Command::ScreenshotOf(
                file_stem(name).ok_or_else(|| error("names use letters, digits, '-' and '_'"))?,
                of.to_ascii_lowercase(),
            ),
            ("film", [amount, name, fps]) => {
                let usage = "a film on its own clock is film DURATION NAME FPSfps, with FPS from 16 to 120, like film 80s pad 30fps";
                let Some(WaitFor::Time(duration)) = wait_for(amount) else {
                    return Err(error(usage));
                };
                let name = file_stem(name)
                    .ok_or_else(|| error("names use letters, digits, '-' and '_'"))?;
                let fps = fps
                    .strip_suffix("fps")
                    .and_then(|fps| fps.parse::<u32>().ok())
                    .filter(|fps| (FILM_FPS_LEAST..=120).contains(fps))
                    .ok_or_else(|| error(usage))?;
                let frames = (duration.as_secs_f64() * f64::from(fps)).round().max(1.0) as u32;
                Command::FilmFrames { name, frames, fps }
            }
            ("film", [amount, rest @ ..]) if rest.len() <= 1 => {
                let Some(WaitFor::Time(duration)) = wait_for(amount) else {
                    return Err(error("film takes a duration like 3s, then a name"));
                };
                let name = match rest {
                    [name] => file_stem(name)
                        .ok_or_else(|| error("names use letters, digits, '-' and '_'"))?,
                    _ => {
                        films += 1;
                        format!("film-{films}")
                    }
                };
                Command::Film(name, duration)
            }
            ("film", _) => return Err(error("film takes a duration like 3s, then a name")),
            ("roll", [name, fps]) => {
                let usage = "usage: roll NAME FPSfps (16 to 120, like roll hud 60fps)";
                let name = file_stem(name)
                    .ok_or_else(|| error("names use letters, digits, '-' and '_'"))?;
                let fps = fps
                    .strip_suffix("fps")
                    .and_then(|fps| fps.parse::<u32>().ok())
                    .filter(|fps| (FILM_FPS_LEAST..=120).contains(fps))
                    .ok_or_else(|| error(usage))?;
                Command::Roll { name, fps }
            }
            ("roll", _) => return Err(error("roll takes a name, then a rate like 60fps")),
            ("cut", []) => Command::Cut,
            ("cut", _) => return Err(error("cut takes no arguments")),
            ("path", ["off"]) => Command::Path(None),
            ("path", [file]) => {
                let text = std::fs::read_to_string(file)
                    .map_err(|why| error(&format!("path: {file}: {why}")))?;
                Command::Path(Some(
                    crate::path::CameraPath::parse(&text)
                        .map_err(|why| error(&format!("path: {file}: {why}")))?,
                ))
            }
            ("path", _) => return Err(error("path takes a file of keys, or off")),
            ("rain", ["off"]) => Command::Rain(None),
            ("rain", [from, to, seconds, start @ ..]) if start.len() <= 1 => {
                let number = |word: &str| word.parse::<f32>().ok().filter(|v| v.is_finite());
                let ramp = (|| {
                    Some(crate::rain::RainRamp {
                        from: number(from)?.clamp(0.0, 1.0),
                        to: number(to)?.clamp(0.0, 1.0),
                        seconds: number(seconds)?.max(0.0),
                        start: start.first().map_or(Some(0.0), |start| number(start))?,
                    })
                })()
                .ok_or_else(|| error(RAIN_USAGE))?;
                Command::Rain(Some(ramp))
            }
            ("rain", _) => return Err(error(RAIN_USAGE)),
            ("lightning", words) if words.len() <= 4 => {
                let number = |word: &str| word.parse::<f32>().ok().filter(|v| v.is_finite());
                let clip = match words.first() {
                    None => Some(1),
                    Some(word) => word
                        .parse::<u8>()
                        .ok()
                        .filter(|clip| (1..=3).contains(clip)),
                };
                let x = words.get(1).map_or(Some(0.0), |word| number(word));
                let y = words.get(2).map_or(Some(0.0), |word| number(word));
                let at = words.get(3).map_or(Some(0.0), |word| number(word));
                match (clip, x, y, at) {
                    (Some(clip), Some(x), Some(y), Some(at)) => {
                        Command::Lightning(crate::LightningStrike {
                            clip,
                            aside: [x, y],
                            at: at.max(0.0),
                        })
                    }
                    _ => return Err(error(LIGHTNING_USAGE)),
                }
            }
            ("lightning", _) => return Err(error(LIGHTNING_USAGE)),
            ("dump", []) => {
                dumps += 1;
                Command::Dump(format!("dump-{dumps}"))
            }
            ("dump", [name]) => Command::Dump(
                file_stem(name).ok_or_else(|| error("names use letters, digits, '-' and '_'"))?,
            ),
            ("size", [width, height]) => {
                let side = |word: &str| word.parse::<u32>().ok().filter(|n| (1..=8192).contains(n));
                match (side(width), side(height)) {
                    (Some(width), Some(height)) => Command::Size(width, height),
                    // A size of 0 by 0 stands for a minimized window.
                    _ if (*width, *height) == ("0", "0") => Command::Size(0, 0),
                    _ => return Err(error(SIZE_USAGE)),
                }
            }
            ("size", _) => return Err(error(SIZE_USAGE)),
            ("net_graph", []) => Command::NetGraph(None),
            ("net_graph", ["on" | "1" | "true"]) => Command::NetGraph(Some(true)),
            ("net_graph", ["off" | "0" | "false"]) => Command::NetGraph(Some(false)),
            ("net_graph", _) => return Err(error("net_graph takes no arguments, `on`, or `off`")),
            ("quit", []) => Command::Quit,
            ("crash", []) => Command::Crash,
            ("ui", words) if !words.is_empty() => {
                Command::Ui(words.iter().map(|word| word.to_string()).collect())
            }
            ("ui", _) => return Err(error("ui takes a request, e.g. ui open main_menu")),
            ("vfx", [row, tag, rest @ ..]) if rest.len() <= 2 => Command::Vfx(
                std::iter::once(row)
                    .chain([tag])
                    .chain(rest)
                    .map(|word| word.to_string())
                    .collect(),
            ),
            ("vfx", _) => {
                return Err(error(
                    "vfx takes a row, a tag, then seconds and a beam's source",
                ));
            }
            ("edit", words) if edits && !words.is_empty() => {
                Command::Edit(edit_words(text["edit".len()..].trim_start()))
            }
            ("edit", _) if edits => {
                return Err(error("edit takes a command, e.g. edit select TAG"));
            }
            ("camera", words) if words.len() == 5 || words.len() == 6 => {
                let numbers: Vec<f32> = words.iter().filter_map(|word| word.parse().ok()).collect();
                if numbers.len() != words.len() || numbers.iter().any(|n: &f32| !n.is_finite()) {
                    return Err(error(CAMERA_USAGE));
                }
                let fov = numbers.get(5).copied();
                if fov.is_some_and(|fov| !(1.0..=170.0).contains(&fov)) {
                    return Err(error("camera: fov is degrees between 1 and 170"));
                }
                Command::Camera(CameraPose {
                    position: [numbers[0], numbers[1], numbers[2]],
                    yaw: numbers[3],
                    pitch: numbers[4],
                    fov,
                })
            }
            ("camera", _) => return Err(error(CAMERA_USAGE)),
            ("sun", [x, y, z]) => {
                let way = [x, y, z].map(|word| word.parse().unwrap_or(f32::NAN));
                if !way.iter().all(|part| part.is_finite()) || way == [0.0; 3] {
                    return Err(error(SUN_USAGE));
                }
                Command::Sun(way)
            }
            ("sun", _) => return Err(error(SUN_USAGE)),
            ("anim", ["run"]) => Command::Anim(None),
            ("anim", [seconds]) => Command::Anim(Some(
                seconds
                    .parse::<f32>()
                    .ok()
                    .filter(|s| s.is_finite() && *s >= 0.0)
                    .ok_or_else(|| error("anim takes seconds (0 or more) or `run`"))?,
            )),
            ("anim", _) => return Err(error("anim takes seconds (0 or more) or `run`")),
            ("tick", ["run"]) => Command::Tick(None),
            ("tick", [tick]) => Command::Tick(Some(
                tick.parse::<u64>()
                    .map_err(|_| error("tick takes a tick of the sim or `run`"))?,
            )),
            ("tick", _) => return Err(error("tick takes a tick of the sim or `run`")),
            ("record", [name, from, to, fps @ ..]) if fps.len() <= 1 => {
                let name = file_stem(name)
                    .ok_or_else(|| error("names use letters, digits, '-' and '_'"))?;
                let seconds = |word: &str| {
                    word.parse::<f32>()
                        .ok()
                        .filter(|s| s.is_finite() && *s >= 0.0)
                };
                let (Some(from), Some(to)) = (seconds(from), seconds(to)) else {
                    return Err(error(RECORD_USAGE));
                };
                let fps = match fps {
                    [] => RECORD_FPS,
                    [fps] => fps
                        .parse()
                        .ok()
                        .filter(|fps| (FILM_FPS_LEAST..=120).contains(fps))
                        .ok_or_else(|| error("record: fps is 1 to 120"))?,
                    _ => unreachable!("guarded"),
                };
                if to <= from {
                    return Err(error("record: to comes after from"));
                }
                commands.extend(record(name, from, to, fps));
                continue;
            }
            ("record", _) => return Err(error(RECORD_USAGE)),
            ("clip", [name, seconds, fps @ ..]) if fps.len() <= 1 => {
                let name = file_stem(name)
                    .ok_or_else(|| error("names use letters, digits, '-' and '_'"))?;
                let seconds = seconds
                    .parse::<f32>()
                    .ok()
                    .filter(|s| s.is_finite() && *s > 0.0)
                    .ok_or_else(|| error(CLIP_USAGE))?;
                let fps = match fps {
                    [] => CLIP_FPS,
                    [fps] => fps
                        .parse()
                        .ok()
                        .filter(|fps| (1..=60).contains(fps))
                        .ok_or_else(|| error("clip: fps is 1 to 60"))?,
                    _ => unreachable!("guarded"),
                };
                commands.extend(clip(name, seconds, fps));
                continue;
            }
            ("clip", _) => return Err(error(CLIP_USAGE)),
            ("dump" | "quit" | "crash", _) | ("screenshot", [_, _, _, ..]) => {
                return Err(error("too many arguments"));
            }
            _ => Command::Line(text.to_string()),
        };
        match &command {
            Command::Roll { .. } if rolling.is_some() => {
                return Err(error("a roll is rolling already: cut it first"));
            }
            Command::Roll { .. } => {
                rolling = Some(error("a roll needs a cut before the script ends"));
            }
            Command::Cut if rolling.take().is_none() => {
                return Err(error("no roll is rolling"));
            }
            Command::Quit | Command::Crash if rolling.is_some() => {
                return Err(error("cut the roll first"));
            }
            // A film sets the game's clock of its own and hands it back to
            // the real one when it ends, under a roll still rolling.
            Command::Film(..) | Command::FilmFrames { .. } if rolling.is_some() => {
                return Err(error("cut the roll before another film"));
            }
            _ => {}
        }
        commands.push(command);
    }
    match rolling {
        Some(error) => Err(error),
        None => Ok(commands),
    }
}

/// A recording: game time held at each frame's moment in turn, a
/// screenshot of each, then the video of them.
fn record(name: String, from: f32, to: f32, fps: u32) -> Vec<Command> {
    let frames = ((to - from) * fps as f32).round().max(1.0) as u32;
    let mut commands: Vec<Command> = (0..frames)
        .flat_map(|frame| {
            [
                Command::Anim(Some(from + frame as f32 / fps as f32)),
                Command::Screenshot(format!("{name}-{frame:04}")),
            ]
        })
        .collect();
    commands.push(Command::Video(Video {
        name,
        frames: Frames::Even {
            from,
            fps,
            count: frames,
        },
    }));
    commands
}

/// A clip: the game running on, a screenshot when each frame's moment has
/// come (later when capturing falls behind), then the video of them.
fn clip(name: String, seconds: f32, fps: u32) -> Vec<Command> {
    let frames = (seconds * fps as f32).round().max(1.0) as u32;
    let mut commands = vec![Command::Clip];
    for frame in 0..frames {
        commands.push(Command::ClipAt(f64::from(frame) * 1000.0 / f64::from(fps)));
        commands.push(Command::Screenshot(format!("{name}-{frame:04}")));
    }
    commands.push(Command::Video(Video {
        name,
        frames: Frames::Clipped(Vec::new()),
    }));
    commands
}

fn wait_for(amount: &str) -> Option<WaitFor> {
    let number = |suffix: &str| amount.strip_suffix(suffix)?.parse::<f64>().ok();
    if let Some(frames) = amount.strip_suffix('f') {
        return frames.parse().ok().map(WaitFor::Frames);
    }
    let seconds = number("ms").map(|ms| ms / 1000.0).or_else(|| number("s"))?;
    (seconds.is_finite() && seconds >= 0.0).then(|| WaitFor::Time(Duration::from_secs_f64(seconds)))
}

fn parse_await(args: &[&str]) -> Result<Command, String> {
    let usage = "await takes POINTER OP VALUE [LIMIT] [or ui ...]";
    let (args, otherwise) = match args.iter().position(|word| *word == "or") {
        Some(at) => match &args[at + 1..] {
            ["ui", words @ ..] if !words.is_empty() => {
                let words = words.iter().map(ToString::to_string).collect();
                (&args[..at], Some(words))
            }
            _ => return Err(usage.to_string()),
        },
        None => (args, None),
    };
    if args.len() < 3 {
        return Err(usage.to_string());
    }
    let pointer = args[0];
    if !pointer.starts_with('/') {
        return Err("await pointer must start with `/` (RFC 6901 JSON pointer)".to_string());
    }
    let op = golden::expect::Op::parse(args[1])
        .ok_or_else(|| format!("unknown await operator `{}`", args[1]))?;
    let mut rest = &args[2..];
    let mut limit = Duration::from_secs(30);
    if rest.len() >= 2
        && let Some(WaitFor::Time(dur)) = rest.last().and_then(|last| wait_for(last))
    {
        limit = dur;
        rest = &rest[..rest.len() - 1];
    }
    let raw_value = rest.join(" ");
    let value: serde_json::Value =
        serde_json::from_str(&raw_value).unwrap_or(serde_json::Value::String(raw_value));
    Ok(Command::Await {
        pointer: pointer.to_string(),
        op,
        value,
        limit,
        otherwise,
    })
}

fn file_stem(name: &str) -> Option<String> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| name.to_string())
}

/// The fewest frames a second a film on its own clock may have. The game
/// catches up at most 8 of its 125 steps a second in one frame, which is
/// 64 ms. A frame longer than that would leave the game behind the film's
/// clock, so a frame must be at most 1/16 of a second.
const FILM_FPS_LEAST: u32 = 16;
