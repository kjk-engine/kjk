//! The saves of the original KOTOR and KOTOR 2 on this computer, found for
//! the import window (`docs/vanilla-save-import-plan.md`, "Platforms and
//! finding the saves").
//!
//! `places` lists the folders where each platform's versions of the games
//! keep their saves: the Steam, GOG and CD installs, Steam Cloud's folders,
//! the folders Windows keeps for old CD installs, the Mac versions' folders,
//! the Linux version's folder and the Windows folders inside Proton. `find`
//! looks in those folders for save folders. For each save it reads only the
//! information file, the party table and the screenshot, through the reader
//! (`fmt_odyssey::save`), so a long list shows quickly. It never writes.
//!
//! Everything the discovery looks with is in `Surroundings`, so tests can
//! give it a fake home folder and fake installs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fmt_odyssey::save::{self, Screenshot, VanillaSave};
use vfs::Game;

/// The operating systems whose places the discovery knows. The Steam Deck
/// runs Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    /// The platform the editor runs on.
    pub fn here() -> Platform {
        if cfg!(windows) {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Linux
        }
    }
}

/// The environment variables the discovery reads. Windows names the user's
/// folders and the program folders in them, and Linux names the folder for
/// a program's data in `XDG_DATA_HOME`.
pub const VARS: [&str; 6] = [
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "SystemDrive",
    "XDG_DATA_HOME",
];

/// What the discovery looks with.
#[derive(Debug, Clone)]
pub struct Surroundings {
    pub platform: Platform,
    /// The user's home folder.
    pub home: Option<PathBuf>,
    /// The values of the variables in `VARS` that are set.
    pub vars: BTreeMap<String, String>,
    /// The installs kjk found, which may be anywhere.
    pub installs: Vec<(Game, PathBuf)>,
    /// Steam's library folders, each holding a `steamapps` folder.
    pub steam_libraries: Vec<PathBuf>,
}

impl Surroundings {
    /// This computer's, with the installs `discovery` found.
    pub fn here(discovery: &vfs::Discovery) -> Surroundings {
        Surroundings {
            platform: Platform::here(),
            home: std::env::home_dir(),
            vars: VARS
                .iter()
                .filter_map(|name| Some((name.to_string(), std::env::var(name).ok()?)))
                .collect(),
            installs: super::locate::installs(discovery),
            steam_libraries: vfs::steam_libraries(),
        }
    }

    /// The folder variable `name` names, when it is set to an absolute
    /// folder. A bare drive such as `C:` is that drive's top folder.
    fn folder(&self, name: &str) -> Option<PathBuf> {
        let value = self.vars.get(name)?.trim();
        let value = if value.ends_with(':') {
            format!("{value}{}", std::path::MAIN_SEPARATOR)
        } else {
            value.to_string()
        };
        let path = PathBuf::from(value);
        path.is_absolute().then_some(path)
    }
}

/// A folder where a version of a game keeps its saves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub game: Game,
    pub folder: PathBuf,
    /// Whether the folder was there when the places were listed.
    pub exists: bool,
}

/// The names each game's folders have: Steam's install folder, the CD's
/// install folder below `Program Files`, GOG's install folder, and the
/// folder below the user's `AppData\Roaming`.
struct Names {
    game: Game,
    steam: &'static str,
    cd: &'static str,
    gog: &'static str,
    roaming: &'static str,
}

const NAMES: [Names; 2] = [
    Names {
        game: Game::Kotor1,
        steam: "swkotor",
        cd: "LucasArts/SWKotOR",
        gog: "Star Wars - KotOR",
        roaming: "LucasArts/kotor",
    },
    Names {
        game: Game::Kotor2,
        steam: "Knights of the Old Republic II",
        cd: "LucasArts/SWKotOR2",
        gog: "Star Wars - KotOR2",
        roaming: "LucasArts/kotor2",
    },
];

/// The two program folders of 64-bit Windows, as the folder Windows keeps
/// for old programs (`VirtualStore`) names them.
const PROGRAM_FOLDERS: [&str; 2] = ["Program Files", "Program Files (x86)"];

/// The folders of a Windows system the Windows versions use: the system
/// drive, the program folders, and the user's `AppData\Roaming` and
/// `AppData\Local`.
struct WindowsFolders {
    drive: Option<PathBuf>,
    programs: Vec<PathBuf>,
    roaming: Option<PathBuf>,
    local: Option<PathBuf>,
}

/// The places being listed, each once.
#[derive(Default)]
struct Places {
    list: Vec<Place>,
}

impl Places {
    fn add(&mut self, game: Game, folders: Vec<PathBuf>) {
        for folder in folders {
            if !self
                .list
                .iter()
                .any(|place| place.game == game && place.folder == folder)
            {
                self.list.push(Place {
                    game,
                    exists: folder.is_dir(),
                    folder,
                });
            }
        }
    }

    /// The save folders of an install of `game` at `root`: `saves`, and
    /// for KOTOR 2 the `cloudsaves` folder of Steam Cloud, which Aspyr's
    /// update of 2015 added. Each folder in it is named after a Steam
    /// account.
    fn install(&mut self, game: Game, roots: Vec<PathBuf>) {
        for root in roots {
            self.add(game, under(&root, "saves"));
            if game == Game::Kotor2 {
                self.add(game, under(&root, "cloudsaves"));
            }
        }
    }

    /// The places of the Windows versions of `games` on a system with the
    /// folders `windows`: the CD's and GOG's install folders, the copy
    /// Windows keeps of a CD install's saves (`VirtualStore`), and the
    /// user's `AppData\Roaming`.
    fn windows(&mut self, games: &[Game], windows: &WindowsFolders) {
        for names in NAMES.iter().filter(|names| games.contains(&names.game)) {
            let game = names.game;
            for programs in &windows.programs {
                self.install(game, under(programs, names.cd));
                self.install(
                    game,
                    under(programs, &format!("GOG Galaxy/Games/{}", names.gog)),
                );
            }
            if let Some(drive) = &windows.drive {
                self.install(game, under(drive, &format!("GOG Games/{}", names.gog)));
            }
            if let Some(local) = &windows.local {
                for programs in PROGRAM_FOLDERS {
                    let kept = format!("VirtualStore/{programs}/{}/saves", names.cd);
                    self.add(game, under(local, &kept));
                }
            }
            if let Some(roaming) = &windows.roaming {
                self.add(game, under(roaming, &format!("{}/saves", names.roaming)));
            }
        }
    }
}

/// The folders at `relative` (parts split by `/`) below `base`. Each part is
/// matched in any case to the names the folder has. Windows and macOS
/// ignore case in names, but Linux does not, and the games write both
/// `saves` and `Saves`. A part no folder has is taken as it is written.
fn under(base: &Path, relative: &str) -> Vec<PathBuf> {
    relative
        .split('/')
        .fold(vec![base.to_path_buf()], |paths, part| {
            paths
                .into_iter()
                .flat_map(|path| {
                    let mut found: Vec<PathBuf> = std::fs::read_dir(&path)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter(|entry| {
                            entry
                                .file_name()
                                .to_string_lossy()
                                .eq_ignore_ascii_case(part)
                        })
                        .map(|entry| entry.path())
                        .collect();
                    if found.is_empty() {
                        found.push(path.join(part));
                    }
                    found.sort();
                    found
                })
                .collect()
        })
}

/// Every folder where a version of KOTOR or KOTOR 2 on `around`'s platform
/// keeps its saves, whether it exists or not.
pub fn places(around: &Surroundings) -> Vec<Place> {
    let mut places = Places::default();
    for (game, root) in &around.installs {
        places.install(*game, vec![root.clone()]);
    }
    for library in &around.steam_libraries {
        for names in &NAMES {
            let root = under(library, &format!("steamapps/common/{}", names.steam));
            places.install(names.game, root);
        }
    }
    let home = |relative: &str| {
        around
            .home
            .as_ref()
            .map_or(Vec::new(), |home| under(home, relative))
    };
    match around.platform {
        Platform::Windows => {
            let windows = WindowsFolders {
                drive: around.folder("SystemDrive"),
                programs: ["ProgramFiles", "ProgramFiles(x86)"]
                    .into_iter()
                    .filter_map(|name| around.folder(name))
                    .collect(),
                roaming: around.folder("APPDATA"),
                local: around.folder("LOCALAPPDATA"),
            };
            places.windows(&[Game::Kotor1, Game::Kotor2], &windows);
        }
        Platform::MacOs => {
            let support = "Library/Application Support";
            let tsl = "Star Wars Knights of the Old Republic II/saves";
            places.add(
                Game::Kotor1,
                home(&format!("{support}/Knights of the Old Republic/saves")),
            );
            places.add(Game::Kotor2, home(&format!("{support}/{tsl}")));
            let app_store = "Library/Containers/com.aspyr.kotor2.appstore/Data";
            places.add(Game::Kotor2, home(&format!("{app_store}/{support}/{tsl}")));
        }
        Platform::Linux => {
            // The Linux version of KOTOR 2 keeps its saves in the folder for
            // programs' data.
            let data = match around.folder("XDG_DATA_HOME") {
                Some(data) => vec![data],
                None => home(".local/share"),
            };
            for data in data {
                places.add(Game::Kotor2, under(&data, "aspyr-media/kotor2/saves"));
            }
            // A Windows version that Steam runs through Proton keeps its
            // saves in a Windows system of its own, one for each game.
            for library in &around.steam_libraries {
                for names in &NAMES {
                    let prefix = format!(
                        "steamapps/compatdata/{}/pfx/drive_c",
                        names.game.steam_app_id()
                    );
                    for drive in under(library, &prefix) {
                        let user = |relative: &str| {
                            under(&drive, &format!("users/steamuser/AppData/{relative}"))
                                .into_iter()
                                .next()
                        };
                        let windows = WindowsFolders {
                            programs: PROGRAM_FOLDERS
                                .iter()
                                .flat_map(|programs| under(&drive, programs))
                                .collect(),
                            roaming: user("Roaming"),
                            local: user("Local"),
                            drive: Some(drive),
                        };
                        places.windows(&[names.game], &windows);
                    }
                }
            }
        }
    }
    places.list
}

/// A save found, as the import window lists it.
#[derive(Debug, Clone)]
pub struct Found {
    /// The save's folder, or the `.zip` it is in.
    pub path: PathBuf,
    /// The name of the folder or the `.zip`, such as `000002 - Game1`.
    pub folder: String,
    /// The save's game: the save's own when it reads, else the game of the
    /// place it was found in.
    pub game: Option<Game>,
    /// When its files were last written, in seconds since 1970. A copied
    /// save's files are dated by the copy.
    pub modified: u64,
    /// What the list shows of it, or why it cannot be imported.
    pub summary: Result<Summary, String>,
}

impl Found {
    /// When the save was made, in seconds since 1970: the time the save
    /// records, else the time its files were last written.
    pub fn saved(&self) -> u64 {
        self.recorded().unwrap_or(self.modified)
    }

    /// The time the save records of when it was made, which only KOTOR 2's
    /// saves have.
    pub fn recorded(&self) -> Option<u64> {
        self.summary
            .as_ref()
            .ok()
            .and_then(|summary| summary.saved_at)
    }
}

/// What the list shows of a save that can be imported.
#[derive(Debug, Clone)]
pub struct Summary {
    pub game: Game,
    /// The name the player gave the save, or the folder's name when the save
    /// has none.
    pub name: String,
    pub area: String,
    pub module: String,
    /// The player character's name, which only KOTOR 2 keeps outside the
    /// save's main file.
    pub character: Option<String>,
    /// The time played, in seconds.
    pub played: u64,
    /// When the save was made, in seconds since 1970, as the save records
    /// it. Only KOTOR 2's saves record it.
    pub saved_at: Option<u64>,
    /// Whether the game made the save on arriving in an area.
    pub autosave: bool,
    pub screen: Option<Screenshot>,
    /// The loading screen an autosave names in place of a screenshot.
    pub loading_screen: Option<String>,
    /// A part that does not read but does not stop the import, in words.
    pub note: Option<String>,
}

/// How deep below a place the discovery looks: Steam Cloud's account
/// folders, the save folders in them, and a save folder copied into
/// another.
const DEPTH: usize = 3;

/// The most folders the discovery opens below all the places together, so
/// a place that holds a huge tree cannot keep it looking for long.
const MAX_FOLDERS: usize = 4096;

/// The files of a save that, besides the screenshot, make a folder a save.
const MAIN_FILE: &str = "SAVEGAME.sav";
const INFO_FILE: &str = "savenfo.res";

/// The files the list reads of each save.
const LISTED_FILES: [&str; 3] = [INFO_FILE, "PARTYTABLE.res", "Screen.tga"];

/// The saves in `places`, the newest first. A save found through two places
/// is listed once.
pub fn find(places: &[Place]) -> Vec<Found> {
    let mut walk = Walk::default();
    for place in places {
        walk.place(&place.folder, Some(place.game));
    }
    walk.sorted()
}

/// The saves at `path`, which the player chose: a save folder, a `.zip`
/// that holds one, or a folder that holds saves, such as a game's `saves`
/// folder. When it holds none, the one entry says why.
pub fn chosen(path: &Path) -> Vec<Found> {
    if !path.is_dir() {
        return vec![zipped(path)];
    }
    let mut walk = Walk::default();
    walk.place(path, None);
    let found = walk.sorted();
    if found.is_empty() {
        return vec![Found {
            path: path.to_path_buf(),
            folder: name_of(path),
            game: None,
            modified: 0,
            summary: Err(
                "No save of KOTOR or KOTOR 2 is in this folder. Choose a save's own folder, such as \"000002 - Game1\", or the folder that contains the saves."
                    .into(),
            ),
        }];
    }
    found
}

/// The save in the `.zip` at `path`, read whole.
fn zipped(path: &Path) -> Found {
    let summary = if save::is_zip(path) {
        save::read_path(path)
            .map_err(|error| {
                format!("The .zip file does not contain a save that can be read. The file {error}.")
            })
            .and_then(|vanilla| summary_of(&vanilla))
    } else {
        Err("This is not a save's folder or a .zip file.".into())
    };
    Found {
        path: path.to_path_buf(),
        folder: name_of(path),
        game: summary.as_ref().ok().map(|summary| summary.game),
        modified: modified(path),
        summary,
    }
}

/// The folders being walked and the saves found in them.
#[derive(Default)]
struct Walk {
    /// The folders opened, by their full paths, so none is opened twice.
    seen: std::collections::BTreeSet<PathBuf>,
    found: Vec<Found>,
}

impl Walk {
    fn place(&mut self, folder: &Path, game: Option<Game>) {
        if folder.is_dir() {
            self.folder(folder, game, 0);
        }
    }

    fn folder(&mut self, folder: &Path, game: Option<Game>, depth: usize) {
        let real = folder
            .canonicalize()
            .unwrap_or_else(|_| folder.to_path_buf());
        if self.seen.len() >= MAX_FOLDERS || !self.seen.insert(real) {
            return;
        }
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                self.found.push(Found {
                    path: folder.to_path_buf(),
                    folder: name_of(folder),
                    game,
                    modified: modified(folder),
                    summary: Err(format!("This folder could not be opened ({error}).")),
                });
                return;
            }
        };
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if let Some(known) = save::save_file(&entry.file_name().to_string_lossy()) {
                files.push((known, path));
            }
        }
        let a_save =
            files.iter().any(|(known, _)| *known != "Screen.tga") || save_like(&name_of(folder));
        if a_save {
            self.found.push(listed(folder, game, &files));
        }
        if depth < DEPTH {
            folders.sort();
            for child in folders {
                self.folder(&child, game, depth + 1);
            }
        }
    }

    fn sorted(mut self) -> Vec<Found> {
        self.found
            .sort_by(|a, b| b.saved().cmp(&a.saved()).then_with(|| a.path.cmp(&b.path)));
        self.found
    }
}

/// Whether a folder's name is a save folder's, as the games write them: six
/// digits, then " - " and the save's name, such as `000002 - Game1`.
fn save_like(name: &str) -> bool {
    name.split_once(" - ").is_some_and(|(number, _)| {
        number.len() == 6 && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

/// The save in `folder`, whose files the reader reads are `files`: each by
/// its usual name, with its path.
fn listed(folder: &Path, game: Option<Game>, files: &[(&'static str, PathBuf)]) -> Found {
    let has = |name: &str| files.iter().any(|(known, _)| *known == name);
    let summary = if !has(MAIN_FILE) {
        Err(format!(
            "This save is missing its main file ({MAIN_FILE}), so it is damaged and cannot be imported."
        ))
    } else if !has(INFO_FILE) {
        Err(format!(
            "This save is missing its information file ({INFO_FILE}), so it is damaged and cannot be imported."
        ))
    } else {
        let read = files
            .iter()
            .filter(|(known, _)| LISTED_FILES.contains(known))
            .filter_map(|(known, path)| Some((known.to_string(), read_limited(path)?)));
        summary_of(&save::read_files(&name_of(folder), read))
    };
    // The files' dates, not the folder's: a folder's date changes whenever
    // a file in it is added or removed, as when a save is copied in.
    let newest = files
        .iter()
        .map(|(_, path)| modified(path))
        .max()
        .unwrap_or_else(|| modified(folder));
    Found {
        path: folder.to_path_buf(),
        folder: name_of(folder),
        game: summary.as_ref().ok().map(|summary| summary.game).or(game),
        modified: newest,
        summary,
    }
}

/// The bytes of the file at `path`, or `None` when it cannot be read or is
/// larger than the reader reads. The reader then counts the file as
/// missing.
fn read_limited(path: &Path) -> Option<Vec<u8>> {
    let size = std::fs::metadata(path).ok()?.len();
    (size <= save::MAX_FILE)
        .then(|| std::fs::read(path).ok())
        .flatten()
}

/// What the list shows of `vanilla`, or why it cannot be imported.
pub fn summary_of(vanilla: &VanillaSave) -> Result<Summary, String> {
    let game = save_import::game_of(vanilla).map_err(|refusal| refusal.to_string())?;
    let info = vanilla.info.as_ref().ok();
    let party = vanilla.party.as_ref().ok();
    let named = |text: &str| (!text.trim().is_empty()).then(|| text.trim().to_string());
    let played = info
        .map(|info| info.time_played)
        .or_else(|| party.and_then(|party| party.played_seconds))
        .unwrap_or(0);
    Ok(Summary {
        game,
        name: info
            .and_then(|info| named(&info.save_name))
            .unwrap_or_else(|| vanilla.folder.clone()),
        area: info.map_or(String::new(), |info| info.area_name.clone()),
        module: info.map_or(String::new(), |info| info.last_module.clone()),
        character: info
            .and_then(|info| info.pc_name.as_deref())
            .or_else(|| party.and_then(|party| party.pc_name.as_deref()))
            .and_then(named),
        played: u64::try_from(played).unwrap_or(0),
        saved_at: info.and_then(|info| info.saved_at()),
        autosave: info.is_some_and(|info| info.autosave),
        screen: vanilla.screen.as_ref().ok().cloned(),
        loading_screen: info
            .and_then(|info| info.screenshot.as_deref())
            .and_then(named),
        note: info.is_none().then(|| {
            "The save's information file does not read, so its name and area are not shown. The import can still bring the save over."
                .to_string()
        }),
    })
}

/// The last part of `path`, as text.
fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// When `path` was last written, in seconds since 1970, or 0 when that is
/// not known.
fn modified(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs())
}

/// When the save was made, as the save's details show it. When the save
/// records no time, the line says that the date is its files'.
pub fn saved_line(found: &Found) -> String {
    let when = super::locate::when(found.saved());
    match found.recorded() {
        Some(_) => format!("{when} (UTC)"),
        None => format!(
            "{when} (UTC). This save does not record when it was made, so this is the date its files were last changed."
        ),
    }
}

/// The time played, in words: "12 hours 5 minutes", "1 hour", "45 minutes"
/// or "less than a minute".
pub fn played(seconds: u64) -> String {
    let (hours, minutes) = (seconds / 3600, seconds / 60 % 60);
    let count = |n: u64, one: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {one}s"),
    };
    match (hours, minutes) {
        (0, 0) => "less than a minute".into(),
        (0, minutes) => count(minutes, "minute"),
        (hours, 0) => count(hours, "hour"),
        (hours, minutes) => format!("{} {}", count(hours, "hour"), count(minutes, "minute")),
    }
}
