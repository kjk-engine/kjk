//! `kjk server-trial`: two players play the whole game on a running `kjk-server`
//! (`docs/SERVER.md`, "A trial with the whole game").
//!
//! The trial starts the program `kjk-server` as the directory and as two universes, with the
//! folders of both games. Then it starts this program twice with `kjk join`. The two games draw
//! everything without a window and play one stage of the trial. Each game writes what it knows
//! into a file and takes pictures, and the trial compares the two. In the next stage both players
//! join again, so every stage also checks that they get back what they left.
//!
//! A game follows a list of commands that is complete when it starts. How to fly to a place depends
//! on where the ship is, and that is known from the end of the stage before.

use std::collections::BTreeSet;
use std::fs::File;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use kjk_game::run_files::Report;
use serde_json::{Value, json};
use vfs::Game;

use crate::bench::run_game;
use crate::sample_mods::copy_dir;

/// How long one stage may take, with the time that the games need to load.
const LONGEST_STAGE: Duration = Duration::from_secs(1_500);
/// How long a universe may need until players can connect.
const LONGEST_START: Duration = Duration::from_secs(120);

/// The planets of the two universes, and the star systems of each.
const PLANETS: [&str; 2] = ["dantooine", "tatooine"];

/// The two players. The first one is the one who does the most.
const PLAYERS: [&str; 2] = ["Anna", "Ben"];

/// The server saves this often, in seconds. The trial keeps the saves before each stage.
const SAVES_EVERY_S: u64 = 5;
/// The file with what the trial itself knew before a stage.
const KNEW: &str = "trial.json";

/// Cells with this number or a higher one are parts of space or rooms inside of ships.
const SPACE: u32 = sim::FIRST_OWN_CELL;

/// Where the players walk to in the port, in metres. Two couriers stand there with their bows
/// close to these places.
const HELMS: [[f64; 2]; 2] = [[0.0, 9.2], [28.0, 9.2]];
/// Places in the axes of a courier, in metres. Its room has the same axes. The airlock is on the left
/// side, and its doorway is at 3 m on the second axis.
///
/// The character stands here in front of the ramp, and nothing of the ship is in its way.
const BEFORE_RAMP: [f64; 2] = [3.0, 7.0];
/// On the way to this place the character goes through the doorway.
const IN_AIRLOCK: [f64; 2] = [3.0, 2.0];
/// The way through the airlock begins here, in the room of the ship.
const BEFORE_AIRLOCK: [f64; 2] = [3.0, 0.5];
/// The character can sit down at the helm from here.
const NEAR_HELM: [f64; 2] = [4.6, 0.5];
/// Ben walks to this place in the passage of the waystation, in metres from its middle. The passage
/// on the other side is the same.
const IN_PASSAGE_M: f64 = 15.0;
/// Anna's ship is at 0 on the second axis after the start, and Ben's is 2 km away. The pilot lets
/// go of the key here, in metres, and then the ship flies on for [`FLIES_ON_M`].
const BESIDE: f64 = -1_300.0;

/// How far a courier with its flight assist flies on from its highest speed, in metres.
const FLIES_ON_M: f64 = 410.0;
/// A courier has reached its highest speed after so many metres.
const FULL_SPEED_AFTER_M: f64 = 1_500.0;

/// How far a place may be from the same place in another game or after a new start, in metres.
const SAME_M: f64 = 1.0;
/// How far a ship may have turned while its pilot was away, in degrees.
const SAME_DEG: f64 = 3.0;
/// A ship that flew to a station by itself is at most this far away from it, in metres.
const NEAR_STATION_M: f64 = 50_000.0;

/// The docking bay on Tatooine and Anchorhead, the area behind its door.
const BAY: &str = "tat_m17ab";
const ANCHORHEAD: &str = "tat_m17aa";
/// The two doors between them. The first one is in the docking bay.
const TO_ANCHORHEAD: Door = Door {
    template: "sw_door_tat005",
    at: [8.98, -46.06],
};
const TO_BAY: Door = Door {
    template: "sw_door_tat003",
    at: [90.41, 148.15],
};
/// A player clicks a door from this far away, in metres.
const CLICKS_FROM_M: f64 = 3.0;

/// The dock port of the waystation, in metres from its middle. It has a second one on the other
/// side.
const PORT: [f64; 3] = [38.0, 0.0, 0.25];
/// Where the pilot stops beside the port, in metres: so far behind it, beside it and below it. The
/// ship has the port on its left side here, and nothing of the station is in its way.
const BESIDE_PORT_M: [f64; 3] = [40.0, 60.0, 30.0];
/// How fast a courier gets faster ahead, back, and to the side or up, in m/s²
/// (`courier_space.rec.toml`).
const AHEAD_M_S2: f64 = 35.0;
const BACK_M_S2: f64 = 45.0;
const ASIDE_M_S2: f64 = 25.0;
/// A shorter push is not worth it, in seconds.
const SHORTEST_PUSH_S: f64 = 0.1;

/// A door that leads to another area.
struct Door {
    /// The name of its template in the files of the game.
    template: &'static str,
    /// Where it is, in metres.
    at: [f64; 2],
}

pub struct Options {
    /// The program of the server. Without it the trial takes the one beside this program.
    pub server: Option<PathBuf>,
    pub size: (u32, u32),
    /// The stage that the trial begins with. An earlier trial has to have come this far.
    pub from: Option<String>,
}

/// The processes of the server. They are killed when this is dropped.
struct Server {
    program: PathBuf,
    folder: PathBuf,
    /// How many times it was started. Each start has log files of its own.
    starts: u32,
    running: Vec<(&'static str, Child)>,
    directory: SocketAddr,
    universes: [SocketAddr; 2],
}

/// Three addresses that are free, for the directory and the two universes.
fn free_addresses() -> Result<[SocketAddr; 3], String> {
    // The sockets stay open until all three ports are known, so no port comes twice.
    let sockets = [0; 3].map(|_| UdpSocket::bind("127.0.0.1:0"));
    let [directory, first, second] = sockets
        .each_ref()
        .map(|socket| socket.as_ref().map_err(text)?.local_addr().map_err(text));
    Ok([directory?, first?, second?])
}

impl Server {
    /// Writes the settings of a server into `folder`.
    fn new(
        program: PathBuf,
        folder: PathBuf,
        games: [&Path; 2],
        [directory, first, second]: [SocketAddr; 3],
    ) -> Result<Self, String> {
        std::fs::create_dir_all(&folder).map_err(text)?;
        let universes = [first, second];
        let mut settings = format!(
            "folder = \"saves\"\nsecret = \"only for a trial on this computer\"\n\
             directory = \"{directory}\"\nsave_every_s = {SAVES_EVERY_S}\nbuild = {}\nkotor1 = {}\nkotor2 = {}\n",
            json!(kjk_game::build_stamp().git_sha),
            json!(games[0].to_string_lossy()),
            json!(games[1].to_string_lossy()),
        );
        for (planet, address) in PLANETS.iter().zip(universes) {
            settings.push_str(&format!(
                "\n[[universes]]\nplanet = \"kjk.space:body/{planet}\"\n\
                 systems = [\"kjk.space:system/{planet}\"]\nlisten = \"{address}\"\n"
            ));
        }
        std::fs::write(folder.join("server.toml"), settings).map_err(text)?;
        Ok(Self {
            program,
            folder,
            starts: 0,
            running: Vec::new(),
            directory,
            universes,
        })
    }

    fn command(&self, words: &[&str]) -> Command {
        let mut command = Command::new(&self.program);
        command.args(words).arg("server.toml");
        command.current_dir(&self.folder);
        command
    }

    /// What `kjk-server check` says about the settings.
    fn check(&self) -> Result<String, String> {
        let done = self.command(&["check"]).output().map_err(text)?;
        let said = String::from_utf8_lossy(&done.stdout).trim().to_string();
        match done.status.success() {
            true => Ok(said),
            false => Err(format!("{said} {}", String::from_utf8_lossy(&done.stderr))),
        }
    }

    fn log(&self, name: &str) -> PathBuf {
        let name = name.replace(' ', "-");
        self.folder
            .join(format!("{name}-start-{}.log", self.starts))
    }

    /// Starts all three processes and waits until players can connect.
    fn start(&mut self) -> Result<Duration, String> {
        let begun = Instant::now();
        self.starts += 1;
        for name in ["directory", "universe 0", "universe 1"] {
            let words: Vec<&str> = name.split(' ').collect();
            let file = File::create(self.log(name)).map_err(text)?;
            let same = file.try_clone().map_err(text)?;
            let mut command = self.command(&words);
            command.stdout(Stdio::from(file)).stderr(Stdio::from(same));
            let child = command
                .spawn()
                .map_err(|why| format!("{} does not start: {why}", self.program.display()))?;
            self.running.push((name, child));
        }
        loop {
            let is_open = |name| {
                let said = std::fs::read_to_string(self.log(name));
                said.is_ok_and(|said| said.contains("players connect to"))
            };
            if is_open("universe 0") && is_open("universe 1") {
                return Ok(begun.elapsed());
            }
            self.all_run()?;
            if begun.elapsed() > LONGEST_START {
                return Err("the universes do not wait for players".to_string());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// It is an error when a process ended by itself.
    fn all_run(&mut self) -> Result<(), String> {
        for (name, child) in &mut self.running {
            if let Some(status) = child.try_wait().map_err(text)? {
                return Err(format!("the process of the {name} ended: {status}"));
            }
        }
        Ok(())
    }

    /// Stops all processes as systemd and Docker do, the directory last. On Windows a program
    /// cannot ask another one to stop, so they are killed there after the time in which a
    /// universe saves.
    fn stop(&mut self) -> Result<(), String> {
        if !cfg!(unix) {
            std::thread::sleep(Duration::from_secs(35));
        }
        while let Some((name, mut child)) = self.running.pop() {
            if !cfg!(unix) {
                child.kill().map_err(text)?;
                child.wait().map_err(text)?;
                continue;
            }
            let number = child.id().to_string();
            let asked = Command::new("kill").arg(number).status();
            asked.map_err(text)?;
            let ended = child.wait().map_err(text)?;
            if !ended.success() {
                return Err(format!("the {name} did not stop well: {ended}"));
            }
        }
        Ok(())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // One that has ended already cannot be killed, and that is fine.
        for (_, child) in &mut self.running {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn text(why: impl ToString) -> String {
    why.to_string()
}

/// The commands of one player in one stage.
#[derive(Default)]
struct Script(Vec<String>);

impl Script {
    /// The player joins and waits until the area is there.
    fn joins() -> Self {
        Self::default().then("wait world").then("wait 4s")
    }

    fn then(mut self, command: impl Into<String>) -> Self {
        self.0.push(command.into());
        self
    }

    /// Writes down what the game knows, and takes a picture.
    fn note(self, name: &str) -> Self {
        self.then(format!("dump {name}"))
            .then(format!("screenshot {name}"))
    }

    /// The character comes from `from` and walks to a place in front of `door`. The player looks at
    /// the door there.
    fn walks_to_door(self, from: [f64; 3], door: &Door) -> Self {
        let way = [0, 1].map(|axis| door.at[axis] - from[axis]);
        let part = CLICKS_FROM_M / way[0].hypot(way[1]);
        let before = [0, 1].map(|axis| door.at[axis] - part * way[axis]);
        // A click needs the door in the picture, and the camera turns only with the character.
        self.goes_to(before)
            .faces(way[1].atan2(way[0]).to_degrees())
    }

    /// The player clicks `door`, and the character goes through it into `area`.
    fn clicks_door(self, door: &Door, area: &str) -> Self {
        // The first click selects a door that is not selected yet. The second one uses it.
        self.then(format!("ui cursor on {}", door.template))
            .then("wait 1s")
            .then("ui mouse tap left")
            .then("wait 500ms")
            .then("ui mouse tap left")
            .then("wait 500ms")
            .then("ui cursor off")
            .then(format!("await /net/area == {area} 90s"))
            .then("await /net/cells_here/0/scene == shown 90s")
            .then("wait 6s")
    }

    /// Holds `key` until the number at `path` is above or below `limit`.
    fn holds(self, key: &str, path: &str, limit: Limit) -> Self {
        let (sign, limit) = match limit {
            Limit::AtLeast(limit) => (">=", limit),
            Limit::AtMost(limit) => ("<=", limit),
        };
        self.then(format!("ui keys hold {key}"))
            .then(format!("await {path} {sign} {limit:.2} 240s"))
            .then(format!("ui keys up {key}"))
    }

    /// The character walks to `to`, in metres. The game corrects the way in each frame, so it does
    /// not matter where the character stands before. The walk is also over when the character has gone
    /// through a doorway into another cell.
    fn goes_to(self, [x, y]: [f64; 2]) -> Self {
        self.then(format!("ui walk to {x:.2} {y:.2}"))
            // Until then the game can still say that the walk before this one is over.
            .then("wait 500ms")
            .then("await /walks_to/over == true 60s")
            .then("wait 1s")
    }

    /// The pilot turns the ship to `to`.
    fn turns_to(self, from: [f64; 3], to: [f64; 3]) -> Self {
        let [x, y, z] = std::array::from_fn(|axis| to[axis] - from[axis]);
        let yaw = y.atan2(x).to_degrees();
        // A view that looks down has a positive angle.
        let pitch = -z.atan2(x.hypot(y)).to_degrees();
        self.then(format!("ui look to {yaw:.2} {pitch:.2}"))
            .then("wait 8s")
    }

    /// The pilot of the ship at the place `nth` of the list flies from `from` to `to`.
    fn flies(self, nth: usize, from: [f64; 3], to: [f64; 3]) -> Self {
        let way: [f64; 3] = std::array::from_fn(|axis| to[axis] - from[axis]);
        let far = distance(from, to);
        let axis = (0..3)
            .max_by(|a, b| way[*a].abs().total_cmp(&way[*b].abs()))
            .unwrap_or(0);
        // On a short way the ship brakes for as long as it got faster.
        let left = match far > FULL_SPEED_AFTER_M {
            true => FLIES_ON_M,
            false => far / 2.0,
        };
        let at = from[axis] + way[axis] * (far - left) / far;
        let limit = match way[axis] > 0.0 {
            true => Limit::AtLeast(at),
            false => Limit::AtMost(at),
        };
        self.turns_to(from, to)
            .holds("KeyW", &format!("/vehicles/crafts/{nth}/at/{axis}"), limit)
            .then("wait 20s")
    }

    /// The pilot pushes the ship by the way `by`, in metres ahead, to the left and up. It goes up
    /// first and to the left last.
    ///
    /// The pilot holds each key for the time that its way needs. A courier speeds up evenly while
    /// the key is down, and its flight assist brakes it evenly afterwards. A script cannot wait for
    /// a place instead, because the picture is behind the world of the server.
    fn pushes(self, by: [f64; 3]) -> Self {
        let ways = [2, 0, 1].map(|axis| {
            let (key, faster, slower) = match (axis, by[axis] > 0.0) {
                (0, true) => ("KeyW", AHEAD_M_S2, BACK_M_S2),
                (0, false) => ("KeyS", BACK_M_S2, AHEAD_M_S2),
                (1, true) => ("KeyA", ASIDE_M_S2, ASIDE_M_S2),
                (1, false) => ("KeyD", ASIDE_M_S2, ASIDE_M_S2),
                (_, true) => ("Space", ASIDE_M_S2, ASIDE_M_S2),
                (_, false) => ("ControlLeft", ASIDE_M_S2, ASIDE_M_S2),
            };
            let in_a_second = faster / 2.0 * (1.0 + faster / slower);
            (key, (by[axis].abs() / in_a_second).sqrt())
        });
        let long = |(_, seconds): &(&str, f64)| *seconds > SHORTEST_PUSH_S;
        ways.into_iter()
            .filter(long)
            .fold(self, |script, (key, seconds)| {
                script
                    .then(format!("ui keys hold {key}"))
                    .then(format!("wait {:.0}ms", seconds * 1000.0))
                    .then(format!("ui keys up {key}"))
                    .then("wait 5s")
            })
    }
}

#[derive(Clone, Copy)]
enum Limit {
    AtLeast(f64),
    AtMost(f64),
}

fn distance(from: [f64; 3], to: [f64; 3]) -> f64 {
    let squares = (from.iter().zip(to)).map(|(a, b)| (a - b) * (a - b));
    squares.sum::<f64>().sqrt()
}

/// What a game wrote down at one moment.
struct Seen(Value);

impl Seen {
    fn number(&self, path: &str) -> Option<f64> {
        self.0.pointer(path)?.as_f64()
    }

    fn point<const N: usize>(&self, path: &str) -> Option<[f64; N]> {
        let mut point = [0.0; N];
        for (nth, number) in point.iter_mut().enumerate() {
            *number = self.number(&format!("{path}/{nth}"))?;
        }
        Some(point)
    }

    fn list(&self, path: &str) -> &[Value] {
        let list = self.0.pointer(path).and_then(Value::as_array);
        list.map_or(&[], Vec::as_slice)
    }

    /// Where the player's own character stands, in metres.
    fn soles(&self) -> Option<[f64; 3]> {
        self.point("/play/soles_m")
    }

    fn seat(&self) -> Option<u64> {
        self.0.pointer("/net/seat")?.as_u64()
    }

    /// The cell that the player's character is in.
    fn home(&self) -> Option<u64> {
        let cells = self.list("/net/cells_here").iter();
        cells
            .filter(|cell| cell["scene"] == "shown")
            .find_map(|cell| cell["cell"].as_u64())
    }

    /// The number of the ship that the player sits in.
    fn ship(&self) -> Option<u64> {
        self.0.pointer("/vehicles/seated/vehicle")?.as_u64()
    }

    /// The place of a ship in the list of ships, and where it is in metres.
    fn craft(&self, number: u64) -> Option<(usize, [f64; 3])> {
        let crafts = self.list("/vehicles/crafts");
        let nth = crafts.iter().position(|craft| craft["id"] == number)?;
        Some((nth, self.point(&format!("/vehicles/crafts/{nth}/at"))?))
    }

    fn of_craft(&self, number: u64, what: &str) -> Option<String> {
        let (nth, _) = self.craft(number)?;
        Some(format!("/vehicles/crafts/{nth}/{what}"))
    }

    fn hull(&self, number: u64) -> Option<f64> {
        self.number(&self.of_craft(number, "hull")?)
    }

    fn is_docked(&self, number: u64) -> Option<bool> {
        self.0.pointer(&self.of_craft(number, "docked")?)?.as_bool()
    }

    /// The rotation of a ship as x, y, z and w.
    fn turned(&self, number: u64) -> Option<[f64; 4]> {
        self.point(&self.of_craft(number, "turned")?)
    }

    /// The number of the station near the ship `own`, and where it is in metres. It has more hull
    /// than any ship.
    fn station(&self, own: u64) -> Option<(u64, [f64; 3])> {
        let numbers = self.list("/vehicles/crafts").iter();
        let others = numbers.filter_map(|craft| craft["id"].as_u64().filter(|id| *id != own));
        let hull = |number: &u64| self.hull(*number).unwrap_or(0.0);
        let station = others.max_by(|a, b| hull(a).total_cmp(&hull(b)))?;
        Some((station, self.craft(station)?.1))
    }

    /// The area that the player's character is in.
    fn area(&self) -> Option<&str> {
        self.0.pointer("/net/area")?.as_str()
    }

    /// Where the character in the seat `seat` stands, in metres. It has to be where this player is.
    fn place_of(&self, seat: u64) -> Option<[f64; 3]> {
        let players = self.list("/net/players");
        let nth = players.iter().position(|player| player["seat"] == seat)?;
        self.point(&format!("/net/players/{nth}/soles_m"))
    }

    /// Whether the picture has the body of the character in the seat `seat`.
    fn draws(&self, seat: u64) -> bool {
        let name = format!("player {seat}");
        let bodies = self.list("/characters/roster");
        bodies.iter().any(|body| body["who"] == name.as_str())
    }

    /// The ships, and whether the model of each is in the scene.
    fn models(&self) -> Vec<(u64, bool)> {
        let crafts = self.list("/vehicles/crafts").iter();
        crafts
            .filter_map(|craft| Some((craft["id"].as_u64()?, craft["model"] == true)))
            .collect()
    }

    /// The players with their names and the rows of their faces.
    fn players(&self) -> Vec<(u64, String, u64)> {
        let players = self.list("/net/players").iter();
        players
            .filter_map(|player| {
                Some((
                    player["seat"].as_u64()?,
                    player["name"].as_str()?.to_string(),
                    player["portrait"].as_u64()?,
                ))
            })
            .collect()
    }
}

/// One player's part in a stage.
struct Played {
    player: &'static str,
    folder: PathBuf,
}

impl Played {
    fn seen(&self, name: &str) -> Result<Seen, String> {
        let file = self.folder.join(format!("{name}.json"));
        let said = std::fs::read(&file)
            .map_err(|why| format!("{} did not write down {name}: {why}", self.player))?;
        let mut all: Value = serde_json::from_slice(&said).map_err(text)?;
        Ok(Seen(all["facts"].take()))
    }
}

/// The two players, and where the pictures go.
struct Table {
    exe: PathBuf,
    out: PathBuf,
    size: (u32, u32),
}

impl Table {
    /// Plays a stage: both players join at the same time and do what their scripts say.
    fn play(&self, stage: &str, parts: &[(SocketAddr, Script); 2]) -> Result<[Played; 2], String> {
        let [first, second] = std::thread::scope(|threads| {
            let running = [0, 1]
                .map(|nth: usize| threads.spawn(move || self.game(PLAYERS[nth], &parts[nth])));
            running.map(|game| {
                let ended = game.join();
                ended.unwrap_or_else(|_| Err("a thread of the trial stopped".to_string()))
            })
        });
        let games = [first?, second?];
        for played in &games {
            self.keep_pictures(stage, played)?;
        }
        Ok(games)
    }

    fn game(
        &self,
        player: &'static str,
        (server, script): &(SocketAddr, Script),
    ) -> Result<Played, String> {
        let home = self.out.join("players").join(player);
        std::fs::create_dir_all(home.join("saves")).map_err(text)?;
        let settings = home.join("settings.json");
        if !settings.exists() {
            let quiet = json!({
                "display.mode": "window",
                "display.vsync": "false",
                "display.frame_gen": "off",
                "display.rt_direct": "off",
                "display.rt_gi": "false",
                "display.rt_reflections": "false",
                "game.autosave": "false",
                "feedback.tutorials": "false",
            });
            std::fs::write(&settings, quiet.to_string()).map_err(text)?;
        }
        let (width, height) = self.size;
        let mut command = Command::new(&self.exe);
        command
            .args(["--size", &format!("{width}x{height}")])
            .args(["join", &server.to_string(), "--name", player, "--headless"])
            .args(["--cmds", &format!("{}; quit", script.0.join("; "))])
            .env("KJK_HOME", &home)
            .env("KJK_SAVES", home.join("saves"))
            .env("KJK_SETTINGS", &settings)
            // A run without a window otherwise forgets which seat of a server is the player's.
            .env("KJK_PLAYER_RUN", "1")
            .env("KJK_MUTE", "1")
            .env("KJK_MOVIES", "0");
        let (folder, status) =
            run_game(&mut command, LONGEST_STAGE).map_err(|why| format!("{player}: {why}"))?;
        if status.is_some_and(|status| status.success()) {
            return Ok(Played { player, folder });
        }
        let log = std::fs::read_to_string(folder.join("kjk.log"));
        let log = log.unwrap_or_else(|_| String::new());
        let last: Vec<&str> = log.lines().rev().take(4).collect();
        let last: Vec<&str> = last.into_iter().rev().collect();
        Err(format!(
            "the game of {player} ended with {status:?} (folder {}). Its log ends with {}",
            folder.display(),
            last.join(" | ")
        ))
    }

    fn keep_pictures(&self, stage: &str, played: &Played) -> Result<(), String> {
        for file in std::fs::read_dir(&played.folder).map_err(text)? {
            let file = file.map_err(text)?.path();
            if file.extension().is_some_and(|kind| kind == "png")
                && let Some(name) = file.file_name()
            {
                let name = format!("{stage}-{}-{}", played.player, name.to_string_lossy());
                std::fs::copy(&file, self.out.join(name)).map_err(text)?;
            }
        }
        Ok(())
    }
}

/// `v`, turned by the rotation x, y, z and w.
fn turned([x, y, z, w]: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let axis = [x, y, z];
    let twice = cross(axis, v).map(|part| 2.0 * part);
    let rest = cross(axis, twice);
    std::array::from_fn(|nth| v[nth] + w * twice[nth] + rest[nth])
}

/// `from`, moved by `by` times `way`.
fn moved(from: [f64; 3], way: [f64; 3], by: f64) -> [f64; 3] {
    std::array::from_fn(|axis| from[axis] + by * way[axis])
}

/// The angle between two rotations, in degrees.
fn between(before: [f64; 4], now: [f64; 4]) -> f64 {
    let dot: f64 = (before.iter().zip(now)).map(|(a, b)| a * b).sum();
    2.0 * dot.abs().min(1.0).acos().to_degrees()
}

/// Waits until the character has gone from the room of a ship into the cell around it.
const IS_OUTSIDE: &str = "await /net/cells_here/0/scene == shown";

/// The commands that both players use in several stages.
impl Script {
    /// The character turns to `yaw`, in degrees, and stands still again. Without this it would run
    /// in an arc. The camera follows a character that is still turning, so after half a turn it needs
    /// a second correction.
    fn faces(self, yaw: f64) -> Self {
        let look = format!("ui look to {yaw:.2} 0");
        let steps = |script: Self| {
            script
                .then(look.clone())
                .then("wait 1s")
                .then("ui keys hold KeyW")
                .then("wait 120ms")
                .then("ui keys up KeyW")
                .then("wait 900ms")
        };
        steps(steps(self)).then(look).then("wait 700ms")
    }

    /// The character sits down at the helm of the ship beside it.
    fn sits_down(self) -> Self {
        self.then("seat pilot")
            .then("await /vehicles/seated/seat >= 0 20s")
            .then("wait 3s")
    }

    /// The ship takes off and flies up into space.
    fn takes_off(self) -> Self {
        self.then("voyage launch")
            .then(format!("await /net/cells_here/0/cell >= {SPACE} 240s"))
            .then("wait 12s")
    }

    /// The ship flies down to the landing place `site`.
    fn lands(self, site: &str) -> Self {
        self.then(format!("voyage land {site}"))
            .then(format!("await /net/cells_here/0/cell < {SPACE} 300s"))
            .then("await /vehicles/seated/travel == null 300s")
            .then("wait 5s")
    }

    /// The ship flies away from its planet until it can jump, and jumps to `system`. It has come up
    /// from Dantooine, and the star is in front of it. A ship cannot jump near a star, so it turns
    /// to the side first.
    fn jumps(self, system: &str) -> Self {
        self.then("ui look to 30 -20")
            .then("wait 8s")
            .then("voyage cruise")
            .then("wait 3s")
            .then("ui keys hold KeyW")
            .then("wait 60s")
            .then("ui keys up KeyW")
            .then("voyage stop")
            .then("wait 5s")
            .then(format!("voyage jump {system}"))
            .then("wait 20s")
            .then("await /vehicles/seated/travel == null 300s")
            .then("wait 8s")
    }

    /// The pilot stands up, walks to the airlock of the courier and leaves it over the ramp or
    /// through the dock port.
    fn gets_out(self) -> Self {
        self.then("seat leave")
            .then("wait 4s")
            .goes_to(BEFORE_AIRLOCK)
            .goes_to(BEFORE_RAMP)
            .then(format!("{IS_OUTSIDE} 15s"))
            .then("wait 3s")
    }

    /// The character walks to the ramp of the courier `ship`, up into the ship and to the helm.
    fn gets_in(self, ship: &Parked) -> Self {
        self.goes_to(ship.place(BEFORE_RAMP))
            .goes_to(ship.place(IN_AIRLOCK))
            // The room of a ship is not a part of the area.
            .then("await /net/area == null 20s")
            .then("wait 2s")
            .goes_to(BEFORE_AIRLOCK)
            .goes_to(NEAR_HELM)
            .sits_down()
    }
}

/// Where a ship stands, in metres, and its rotation.
struct Parked {
    at: [f64; 3],
    turn: [f64; 4],
}

impl Parked {
    fn of(seen: &Seen, ship: u64) -> Result<Self, String> {
        let found = seen.craft(ship).zip(seen.turned(ship));
        let ((_, at), turn) = found.ok_or("a player does not see the own ship")?;
        Ok(Self { at, turn })
    }

    /// The place `[x, y]` in the axes of the ship, seen from the area around it.
    fn place(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [x, y, _] = moved(self.at, turned(self.turn, [x, y, 0.0]), 1.0);
        [x, y]
    }
}

/// The trial, and what both games wrote down last.
struct Trial {
    table: Table,
    server: Server,
    report: Report,
    last: Option<[Seen; 2]>,
    /// The numbers of the players' ships.
    ships: [u64; 2],
}

impl Trial {
    fn check(&mut self, pass: bool, what: String) {
        self.report.check(pass, what);
    }

    /// Both players play a stage. Each one joins the universe with the number in `parts`. What they
    /// see first has to be what they saw last in the stage before.
    fn play(&mut self, stage: &str, parts: [(usize, Script); 2]) -> Result<[Played; 2], String> {
        outln!("  {stage}");
        let begun = Instant::now();
        let parts = parts.map(|(nth, script)| (self.server.universes[nth], script));
        let games = self.table.play(stage, &parts)?;
        self.server.all_run()?;
        outln!("    played in {} s", begun.elapsed().as_secs());
        let Some(before) = self.last.take() else {
            return Ok(games);
        };
        for (game, before) in games.iter().zip(before) {
            let what = back(&before, &game.seen("1-back")?);
            let pass = what.is_ok();
            let what = what.unwrap_or_else(|why| why);
            self.check(pass, format!("{} joined again: {what}", game.player));
        }
        Ok(games)
    }

    /// Remembers the dumps with these names for the next stage.
    fn ends(&mut self, games: &[Played; 2], names: [&str; 2]) -> Result<(), String> {
        let [first, second] = games;
        self.last = Some([first.seen(names[0])?, second.seen(names[1])?]);
        Ok(())
    }

    fn starts_again(&mut self) -> Result<(), String> {
        self.server.stop()?;
        let took = self.server.start()?;
        let what = format!(
            "the server stopped and was ready again after {:.1} s",
            took.as_secs_f64()
        );
        self.check(true, what);
        Ok(())
    }

    /// Both players arrive, walk to a ship each and fly up. Anna flies to Ben's ship.
    fn arrive(&mut self) -> Result<(), String> {
        let both = "await /net/players/1/seat >= 0 240s";
        let begins = || Script::joins().then(both).then("wait 3s").note("1-port");
        let anna = begins()
            .goes_to(HELMS[0])
            .sits_down()
            .note("2-helm")
            .takes_off()
            .then("wait 20s")
            .turns_to([0.0; 3], [0.0, -1.0, 0.0])
            .holds("KeyW", "/vehicles/crafts/0/at/1", Limit::AtMost(BESIDE))
            .then("wait 25s")
            .note("3-both");
        let ben = begins()
            // Ben walks past the ship of Anna first.
            .goes_to([HELMS[1][0], 0.0])
            .goes_to(HELMS[1])
            .sits_down()
            .note("2-helm")
            .takes_off()
            .turns_to([0.0; 3], [0.0, 1.0, 0.0])
            .then(format!("await /vehicles/crafts/0/at/1 <= {BESIDE} 240s"))
            .then("wait 25s")
            .note("3-both");
        let games = self.play("arrive", [(0, anna), (0, ben)])?;
        let ports = [games[0].seen("1-port")?, games[1].seen("1-port")?];
        for (port, player) in ports.iter().zip(PLAYERS) {
            let names: BTreeSet<_> = port
                .players()
                .into_iter()
                .map(|(_, name, _)| name)
                .collect();
            let all = PLAYERS.iter().all(|name| names.contains(*name));
            self.check(
                all,
                format!("{player} sees the players {names:?} in the port"),
            );
        }
        self.agree(&games, "3-both")?;
        self.ends(&games, ["3-both", "3-both"])
    }

    /// Both games show both ships, at the same places.
    fn agree(&mut self, games: &[Played; 2], name: &str) -> Result<(), String> {
        let seen = [games[0].seen(name)?, games[1].seen(name)?];
        for (nth, own) in seen.iter().enumerate() {
            let ship = own.ship().ok_or("a player does not sit in a ship")?;
            self.ships[nth] = ship;
            let [one, other] = [&seen[0], &seen[1]].map(|seen| seen.craft(ship));
            let apart = one.zip(other).map(|(one, other)| distance(one.1, other.1));
            self.check(
                apart.is_some_and(|apart| apart < SAME_M),
                format!(
                    "both players see the ship {ship}, and its two places are {apart:.2?} m apart"
                ),
            );
        }
        Ok(())
    }

    /// Both ships land in the courtyard on Dantooine, and the players get out and meet.
    fn land(&mut self) -> Result<(), String> {
        let meets = "await /net/players/1/soles_m != null 240s";
        let script = |waits: &str| {
            Script::joins()
                .note("1-back")
                .then(waits)
                .lands("dantooine_courtyard")
                .note("2-landed")
                .gets_out()
                .note("3-outside")
                .then(meets)
                .then("wait 20s")
                .note("4-met")
        };
        // The second ship comes down when the first one has its place.
        let parts = [(0, script("wait 1s")), (0, script("wait 25s"))];
        let games = self.play("land", parts)?;
        let seen = [games[0].seen("4-met")?, games[1].seen("4-met")?];
        let areas = seen.each_ref().map(Seen::area);
        self.check(
            areas[0].is_some() && areas[0] == areas[1],
            format!("both players walked out of their ships into the area {areas:?}"),
        );
        for (nth, own) in seen.iter().enumerate() {
            let other = &seen[1 - nth];
            let is_drawn = own.seat().is_some_and(|seat| {
                let [one, other] = [&seen[0], &seen[1]].map(|seen| seen.draws(seat));
                one && other
            });
            self.check(
                is_drawn,
                format!("both games draw the character of {}", PLAYERS[nth]),
            );
            let place = own.seat().and_then(|seat| other.place_of(seat));
            let apart = own
                .soles()
                .zip(place)
                .map(|(own, there)| distance(own, there));
            self.check(
                apart.is_some_and(|apart| apart < SAME_M),
                format!(
                    "{} sees {} {apart:.2?} m from where {} is",
                    PLAYERS[1 - nth],
                    PLAYERS[nth],
                    PLAYERS[nth]
                ),
            );
        }
        self.ends(&games, ["4-met", "4-met"])
    }

    /// Both players walk back into their ships. Anna jumps to the universe of the other process and
    /// lands there. Ben jumps to a station.
    fn travel(&mut self) -> Result<(), String> {
        let [first, second] = self.last.as_ref().ok_or("no stage was played before")?;
        let anna = Parked::of(first, self.ships[0])?;
        let ben = Parked::of(second, self.ships[1])?;
        let up = |ship: Parked| {
            let script = Script::joins().note("1-back").gets_in(&ship);
            script.note("2-helm").takes_off().note("3-up")
        };
        let anna = up(anna)
            .jumps("tatooine")
            .note("4-tatooine")
            .lands("tatooine_docking_bay")
            .note("5-landed")
            .gets_out()
            .note("6-outside");
        let ben = up(ben)
            .jumps("halvane")
            .then("voyage cruise halvane_waystation")
            .then("wait 3s")
            .then("await /vehicles/seated/travel == null 300s")
            .then("wait 5s")
            .note("4-station")
            .then("ui look to 0 0")
            .then("wait 6s")
            .note("5-turned");
        let games = self.play("travel", [(0, anna), (0, ben)])?;
        for (nth, game) in games.iter().enumerate() {
            let ships = game.seen("3-up")?.models();
            let own = ships.iter().any(|(id, has)| *id == self.ships[nth] && *has);
            self.check(
                own && ships.iter().all(|(_, has)| *has),
                format!(
                    "the ships that {} has in space, and whether each has a model: {ships:?}",
                    PLAYERS[nth]
                ),
            );
        }
        let bay = games[0].seen("6-outside")?;
        let (area, ship) = (bay.area(), bay.craft(self.ships[0]));
        self.check(
            area == Some(BAY) && ship.is_some() && bay.ship().is_none(),
            format!("Anna flew to the universe of the other process, landed and walked out into the area {area:?}"),
        );
        let is_there = |player: &(u64, String, u64)| player.1 == PLAYERS[0];
        let here = bay.players().iter().any(is_there);
        let gone = !games[1].seen("5-turned")?.players().iter().any(is_there);
        self.check(
            here && gone,
            format!(
                "the other universe has Anna: {here}, and Ben's universe no longer has her: {gone}"
            ),
        );
        let near = games[1].seen("5-turned")?;
        let far = near.station(self.ships[1]).map(|(_, station)| station);
        let own = near.craft(self.ships[1]).map(|(_, at)| at);
        let far = far.zip(own).map(|(there, here)| distance(there, here));
        self.check(
            far.is_some_and(|far| far < NEAR_STATION_M),
            format!("Ben flew to the waystation, which is {far:.0?} m away"),
        );
        self.ends(&games, ["6-outside", "5-turned"])
    }

    /// Anna talks to the officer in the docking bay and goes through the door to Anchorhead. Ben
    /// flies to the port of the station and shoots at the station.
    fn visit(&mut self) -> Result<(), String> {
        let [bay, space] = self.last.as_ref().ok_or("no stage was played before")?;
        let from = bay.soles().ok_or("Anna has no place in the docking bay")?;
        let answers = |script: Script, key: &str| {
            script
                .then("await /dialogue/answering == true 60s")
                .then(format!("ui keys tap {key}"))
                .then("wait 3s")
        };
        let anna = answers(answers(Script::joins().note("1-back"), "Digit3"), "Digit4")
            .then("await /dialogue == null 180s")
            .then("wait 4s")
            .note("2-talked")
            .walks_to_door(from, &TO_ANCHORHEAD)
            .note("3-door")
            .clicks_door(&TO_ANCHORHEAD, ANCHORHEAD)
            .note("4-anchorhead");
        let ben = Docking::plan(space)?.script(Script::joins().note("1-back"));
        let games = self.play("visit", [(1, anna), (0, ben)])?;
        let area = games[0].seen("4-anchorhead")?;
        self.check(
            area.area() == Some(ANCHORHEAD),
            format!(
                "Anna talked to the officer and went through a door into the area {:?}",
                area.area()
            ),
        );
        let looks = ["3-fires", "3-fires-2", "3-fires-3", "3-fires-4"];
        let fires = looks.map(|name| games[1].seen(name).ok()?.number("/vehicles/shots"));
        self.check(
            fires.iter().flatten().any(|shots| *shots > 0.0),
            format!("Ben looks four times and sees so many shots of his ship: {fires:?}"),
        );
        let hulls = ["1-back", "4-shot"].map(|name| {
            let seen = games[1].seen(name).ok()?;
            seen.hull(seen.station(self.ships[1])?.0)
        });
        self.check(
            hulls[0]
                .zip(hulls[1])
                .is_some_and(|(before, after)| after < before),
            format!("the hull of the station before and after the shots: {hulls:?}"),
        );
        self.ends(&games, ["4-anchorhead", "5-beside"])
    }

    /// Ben brings his ship to the port in two stages. Each one begins with the exact way to the
    /// port. In the second one he docks and walks into the station.
    fn dock(&mut self) -> Result<(), String> {
        let ways = |trial: &Self, side: f64| -> Result<[f64; 3], String> {
            let [_, space] = trial.last.as_ref().ok_or("no stage was played before")?;
            let [ahead, left, up] = space
                .point("/vehicles/seated/port")
                .ok_or("Ben's ship is not near a port")?;
            Ok([ahead, left - side, up])
        };
        let waits = || Script::joins().note("1-back").then("wait 5s");
        let closer = waits().pushes(ways(self, 6.0)?).note("2-closer");
        let games = self.play("closer", [(1, waits()), (0, closer)])?;
        self.ends(&games, ["1-back", "2-closer"])?;

        let side = {
            let [_, space] = self.last.as_ref().ok_or("no stage was played before")?;
            let own = Parked::of(space, self.ships[1])?.at;
            let (station, _) = space.station(self.ships[1]).ok_or("Ben sees no station")?;
            let station = Parked::of(space, station)?;
            let ahead = station.place([1.0, 0.0]);
            let front = [0, 1]
                .map(|axis| (ahead[axis] - station.at[axis]) * (own[axis] - station.at[axis]));
            (front[0] + front[1]).signum()
        };
        let docks = waits()
            .pushes(ways(self, 1.5)?)
            .note("2-close")
            .then("ui keys tap KeyH")
            .then("wait 8s")
            .note("3-docked")
            .gets_out()
            .goes_to([side * IN_PASSAGE_M, 0.0])
            .note("4-station");
        let games = self.play("dock", [(1, waits()), (0, docks)])?;
        let docked = games[1].seen("3-docked")?;
        let way = games[1]
            .seen("2-close")?
            .point::<3>("/vehicles/seated/port");
        self.check(
            docked.is_docked(self.ships[1]) == Some(true),
            format!("Ben docked at the station, from a place with the way {way:.1?} m to the port"),
        );
        let inside = games[1].seen("4-station")?;
        let rooms = [docked.home(), inside.home()];
        self.check(
            inside.ship().is_none() && rooms[0] != rooms[1],
            format!(
                "Ben walked out of the room of his ship into the one of the station: {rooms:?}"
            ),
        );
        self.ends(&games, ["1-back", "4-station"])
    }

    /// Both players are back in the same places. Anna goes back through the door, and her ship
    /// stands in the docking bay.
    fn come_back(&mut self) -> Result<(), String> {
        let [anchorhead, _] = self.last.as_ref().ok_or("no stage was played before")?;
        let from = anchorhead
            .soles()
            .ok_or("Anna has no place in Anchorhead")?;
        let anna = Script::joins()
            .note("1-back")
            .walks_to_door(from, &TO_BAY)
            .clicks_door(&TO_BAY, BAY)
            .note("2-bay");
        let ben = Script::joins().note("1-back").then("wait 5s");
        let games = self.play("come-back", [(1, anna), (0, ben)])?;
        let bay = games[0].seen("2-bay")?;
        let ship = bay.craft(self.ships[0]);
        self.check(
            bay.area() == Some(BAY) && ship.is_some(),
            format!("Anna went back through the door, and her ship stands in the bay: {ship:?}"),
        );
        self.ends(&games, ["2-bay", "1-back"])
    }

    /// Anna goes back into her ship over the ramp. The docking bay was stored with the ship while
    /// she was in Anchorhead, and the server has started again since then.
    fn board(&mut self) -> Result<(), String> {
        let [bay, _] = self.last.as_ref().ok_or("no stage was played before")?;
        let ship = Parked::of(bay, self.ships[0])?;
        let anna = Script::joins()
            .note("1-back")
            .goes_to(ship.place(BEFORE_RAMP))
            .note("2-ramp")
            .gets_in(&ship)
            .note("3-helm");
        let ben = Script::joins().note("1-back").then("wait 5s");
        let games = self.play("board", [(1, anna), (0, ben)])?;
        let ship = games[0].seen("3-helm")?.ship();
        self.check(
            ship == Some(self.ships[0]),
            format!("Anna walked over the ramp and sits at the helm of the ship {ship:?}"),
        );
        self.ends(&games, ["3-helm", "1-back"])
    }

    /// All stages, or those from the stage `from` on. The server stops and starts again before two of
    /// them.
    fn all(&mut self, from: usize) -> Result<(), String> {
        let said = self.server.check()?;
        self.check(true, format!("kjk-server check: {said}"));
        self.server.start()?;
        for (nth, (name, begins_again, stage)) in STAGES.iter().enumerate().skip(from) {
            if nth > from {
                self.keeps(name)?;
                if *begins_again {
                    self.starts_again()?;
                }
            }
            stage(self)?;
        }
        self.server.stop()
    }

    /// Keeps the saves of the server and of the players, so that a later trial can begin with the
    /// stage `name`.
    fn keeps(&mut self, name: &str) -> Result<(), String> {
        // The players have left, and the server saves once more.
        std::thread::sleep(Duration::from_secs(SAVES_EVERY_S + 2));
        self.server.all_run()?;
        let kept = kept(&self.table.out, name);
        if kept.exists() {
            std::fs::remove_dir_all(&kept).map_err(text)?;
        }
        for folder in ["server", "players"] {
            copy_dir(&self.table.out.join(folder), &kept.join(folder)).map_err(text)?;
        }
        let [first, second] = self.last.as_ref().ok_or("no stage was played before")?;
        let [one, two] = self.server.universes;
        let addresses = [self.server.directory, one, two].map(|address| address.to_string());
        let knew = json!({
            "ships": self.ships,
            "last": [first.0, second.0],
            "addresses": addresses,
        });
        std::fs::write(kept.join(KNEW), knew.to_string()).map_err(text)
    }
}

/// The name of a stage, whether the server stops and starts again before it, and what plays it.
type Stage = (&'static str, bool, fn(&mut Trial) -> Result<(), String>);

const STAGES: [Stage; 7] = [
    ("arrive", false, Trial::arrive),
    ("land", true, Trial::land),
    ("travel", false, Trial::travel),
    ("visit", false, Trial::visit),
    ("dock", false, Trial::dock),
    ("come-back", true, Trial::come_back),
    ("board", false, Trial::board),
];

/// The folder with everything that a trial needs to begin with the stage `name`.
fn kept(out: &Path, name: &str) -> PathBuf {
    out.join("before").join(name)
}

/// What the trial itself knew before a stage.
struct Knew {
    ships: [u64; 2],
    last: Option<[Seen; 2]>,
    addresses: [SocketAddr; 3],
}

impl Knew {
    fn read(kept: &Path) -> Result<Self, String> {
        let said = std::fs::read(kept.join(KNEW))
            .map_err(|why| format!("no earlier trial came to this stage: {why}"))?;
        let mut all: Value = serde_json::from_slice(&said).map_err(text)?;
        let addresses: [String; 3] =
            serde_json::from_value(all["addresses"].take()).map_err(text)?;
        let [directory, first, second] = addresses.map(|address| address.parse().map_err(text));
        let [one, two]: [Value; 2] = serde_json::from_value(all["last"].take()).map_err(text)?;
        Ok(Self {
            ships: serde_json::from_value(all["ships"].take()).map_err(text)?,
            last: Some([Seen(one), Seen(two)]),
            addresses: [directory?, first?, second?],
        })
    }
}

/// Compares what a player sees after joining again with what was there before.
fn back(before: &Seen, now: &Seen) -> Result<String, String> {
    let me = |seen: &Seen| {
        let seat = seen.seat()?;
        seen.players()
            .into_iter()
            .find(|(there, ..)| *there == seat)
    };
    let (was, is) = (me(before), me(now));
    if is.is_none() || was != is {
        return Err(format!("the player was {was:?} and is {is:?}"));
    }
    if before.area() != now.area() || before.ship() != now.ship() {
        let place = |seen: &Seen| format!("{:?} in the ship {:?}", seen.area(), seen.ship());
        return Err(format!(
            "the player was at {} and is at {}",
            place(before),
            place(now)
        ));
    }
    let is_drawn = |seen: &Seen| seen.seat().is_some_and(|seat| seen.draws(seat));
    if is_drawn(before) && !is_drawn(now) {
        return Err("the player's own character is not in the picture any more".to_string());
    }
    let apart = before.soles().zip(now.soles());
    let apart = apart.map(|(before, now)| distance(before, now));
    if apart.is_none_or(|apart| apart > SAME_M) {
        return Err(format!(
            "the player is {apart:.2?} m away from the old place"
        ));
    }
    let mut ships = 0;
    for craft in before.list("/vehicles/crafts") {
        let number = craft["id"].as_u64().ok_or("a ship has no number")?;
        let places = before.craft(number).zip(now.craft(number));
        let moved = places.map(|((_, before), (_, now))| distance(before, now));
        if moved.is_none_or(|moved| moved > SAME_M) {
            return Err(format!(
                "the ship {number} is {moved:.2?} m away from its old place"
            ));
        }
        let turns = before.turned(number).zip(now.turned(number));
        let turned = turns.map(|(before, now)| between(before, now));
        if turned.is_none_or(|turned| turned > SAME_DEG) {
            return Err(format!(
                "the ship {number} has turned by {turned:.1?} degrees"
            ));
        }
        if before.hull(number) != now.hull(number) {
            return Err(format!("the hull of the ship {number} is not the same"));
        }
        ships += 1;
    }
    Ok(format!(
        "the name, the face, the seat and the place are the same, and so are the places, the directions and the hulls of {ships} ships"
    ))
}

/// How a pilot brings a courier to the port of the station.
struct Docking {
    /// The place of the own ship in the list of ships, and where it is.
    ship: (usize, [f64; 3]),
    /// Close to the port, with the port on the left, and a bit behind it and below it.
    goal: [f64; 3],
    /// The middle of the station.
    middle: [f64; 3],
    /// Where the ship looks when its own port, which is on its left side, looks at the station.
    yaw: f64,
}

impl Docking {
    fn plan(seen: &Seen) -> Result<Self, String> {
        let own = seen.ship().ok_or("Ben does not sit in a ship")?;
        let ship = seen.craft(own).ok_or("Ben does not see his ship")?;
        let (station, middle) = seen.station(own).ok_or("Ben sees no station")?;
        let turn = seen.turned(station).ok_or("the station has no direction")?;
        let sides = [1.0, -1.0].map(|side| {
            let out = turned(turn, [side, 0.0, 0.0]);
            let port = moved(
                middle,
                turned(turn, [side * PORT[0], PORT[1], PORT[2]]),
                1.0,
            );
            (out, port)
        });
        let far = |side: &&([f64; 3], [f64; 3])| distance(ship.1, side.1);
        let nearer = sides.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        let (out, port) = *nearer.ok_or("the station has no port")?;
        let yaw = out[1].atan2(out[0]).to_degrees() + 90.0;
        let ahead = [yaw.to_radians().cos(), yaw.to_radians().sin(), 0.0];
        let [behind, side, below] = BESIDE_PORT_M;
        let side = moved(port, out, side);
        Ok(Self {
            ship,
            goal: moved(moved(side, ahead, -behind), [0.0, 0.0, 1.0], -below),
            middle,
            yaw,
        })
    }

    /// The ship flies to the station, shoots at it and turns beside its port.
    fn script(&self, script: Script) -> Script {
        let (nth, at) = self.ship;
        script
            .flies(nth, at, self.goal)
            .turns_to(self.goal, self.middle)
            .note("2-aims")
            .then("ui key hold attack")
            .then("wait 1500ms")
            .note("3-fires")
            // There is not always a shot on its way, so the trial looks a few times.
            .then("dump 3-fires-2")
            .then("wait 350ms")
            .then("dump 3-fires-3")
            .then("wait 350ms")
            .then("dump 3-fires-4")
            .then("wait 2s")
            .then("ui key up attack")
            .then("wait 2s")
            .note("4-shot")
            .then(format!("ui look to {:.2} 0", self.yaw))
            .then("wait 8s")
            .note("5-beside")
    }
}

pub fn run(options: &Options) -> ExitCode {
    let mut report = Report::default();
    match prepared(options, std::mem::take(&mut report)) {
        Ok((mut trial, from)) => {
            if let Err(why) = trial.all(from) {
                trial.check(false, why);
            }
            outln!("  pictures: {}", trial.table.out.display());
            report = trial.report;
        }
        Err(why) => report.check(false, why),
    }
    report.finish(json!({}))
}

/// The server and the two players, and the number of the first stage. The folders are empty, or they
/// are as an earlier trial kept them before this stage.
fn prepared(options: &Options, report: Report) -> Result<(Trial, usize), String> {
    let from = match &options.from {
        None => 0,
        Some(from) => {
            let nth = STAGES.iter().position(|(name, ..)| name == from);
            nth.ok_or_else(|| {
                let names = STAGES.map(|(name, ..)| name).join(", ");
                format!("there is no stage {from}. The stages are {names}")
            })?
        }
    };
    let exe = std::env::current_exe().map_err(text)?;
    let beside = exe.with_file_name(format!("kjk-server{}", std::env::consts::EXE_SUFFIX));
    let program = options.server.clone().unwrap_or(beside);
    let program = std::path::absolute(program).map_err(text)?;
    if !program.is_file() {
        return Err(format!(
            "there is no program {}. Build kjk-server, or name it with --server",
            program.display()
        ));
    }
    let found = kjk_game::discover();
    let [one, two] = [Game::Kotor1, Game::Kotor2].map(|game| {
        let install = found.get(game);
        install.ok_or_else(|| format!("the trial needs {}, which is not here", game.key()))
    });
    let games = [one?.root.clone(), two?.root.clone()];
    let out = std::path::absolute(kjk_game::run_files::artifacts().join("server-trial"));
    let out = out.map_err(text)?;
    let knew = match from {
        // The players of an earlier trial and the save of its server are not wanted.
        0 => {
            if out.exists() {
                std::fs::remove_dir_all(&out).map_err(text)?;
            }
            Knew {
                ships: [0, 0],
                last: None,
                addresses: free_addresses()?,
            }
        }
        from => {
            let kept = kept(&out, STAGES[from].0);
            let knew = Knew::read(&kept)?;
            for folder in ["server", "players"] {
                let there = out.join(folder);
                if there.exists() {
                    std::fs::remove_dir_all(&there).map_err(text)?;
                }
                copy_dir(&kept.join(folder), &there).map_err(text)?;
            }
            knew
        }
    };
    let server = Server::new(
        program,
        out.join("server"),
        games.each_ref().map(|game| &**game),
        knew.addresses,
    )?;
    let trial = Trial {
        table: Table {
            exe,
            out,
            size: options.size,
        },
        server,
        report,
        last: knew.last,
        ships: knew.ships,
    };
    Ok((trial, from))
}
