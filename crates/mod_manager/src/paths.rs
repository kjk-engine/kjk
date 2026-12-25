//! The mod service's files on disk (plan section 5.4). Every path sits in
//! the kjk folder (`store::kjk_folder`).

use std::path::{Path, PathBuf};

use vfs::Game;

use crate::Games;

/// The start of the `settings.json` keys that name a game's active profile,
/// such as `mods.profile.tsl`.
pub const ACTIVE_KEY_PREFIX: &str = "mods.profile.";

/// The kjk folder and the mod service's files in it.
#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
    /// The `settings.json` file. `KJK_SETTINGS` names another one, as it
    /// does for the game.
    pub settings: PathBuf,
    /// The folder of "My mods". `KJK_STUDIO_PROJECTS` names another one, as
    /// it does for kjk Studio.
    pub projects: PathBuf,
    /// The saves folder. `KJK_SAVES` names another one, as it does for the
    /// game.
    pub saves: PathBuf,
    /// The player's Downloads folder, where an AI may name an archive.
    /// `KJK_DOWNLOADS` names another one. It is `None` when kjk cannot find
    /// the home folder, or when the folder is one that an AI may not use
    /// ([`downloads_inside`]).
    pub user_downloads: Option<PathBuf>,
    /// How the service finds the games on this computer.
    pub games: Games,
}

impl Paths {
    /// The paths of the kjk folder that `store::kjk_folder` finds from the
    /// environment, or `None` when it finds none.
    pub fn from_env() -> Option<Paths> {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let mut paths = Paths::at(store::kjk_folder(var)?);
        if let Some(settings) = var("KJK_SETTINGS") {
            paths.settings = PathBuf::from(settings);
        }
        if let Some(projects) = var("KJK_STUDIO_PROJECTS") {
            paths.projects = PathBuf::from(projects);
        }
        if let Some(saves) = var("KJK_SAVES") {
            paths.saves = PathBuf::from(saves);
        }
        if let Some(downloads) = var("KJK_DOWNLOADS") {
            let downloads = PathBuf::from(downloads);
            paths.user_downloads = match home_folder() {
                Some(home) => downloads_inside(downloads, &home),
                None => downloads.is_absolute().then_some(downloads),
            };
        }
        Some(paths)
    }

    /// The paths of the kjk folder `root`.
    pub fn at(root: impl Into<PathBuf>) -> Paths {
        let root = root.into();
        Paths {
            settings: root.join("settings.json"),
            projects: root.join("studio").join("projects"),
            saves: root.join("saves"),
            user_downloads: downloads_folder(),
            games: Games::default(),
            root,
        }
    }

    /// The folders in which an AI may name a mod's files (plan section
    /// 9.5): the Downloads folder, `<kjk>/mods` and "My mods".
    pub fn ai_folders(&self) -> agent_guard::ModFolders {
        agent_guard::ModFolders {
            downloads: self.user_downloads.clone(),
            mods: Some(self.mods()),
            my_mods: Some(self.projects.clone()),
        }
    }

    /// The folders on this computer that an answer can name. The player, the
    /// system or kjk named them, and no mod did.
    pub(crate) fn known_folders(&self) -> Vec<PathBuf> {
        let kjk = [self.root.clone(), self.projects.clone(), self.library()];
        (kjk.into_iter())
            .chain(self.user_downloads.clone())
            .chain(home_folder())
            .chain(std::env::var_os("KJK_STORE").map(PathBuf::from))
            .collect()
    }

    /// Whether `folder` is in My mods, in the library, in the Downloads folder
    /// or anywhere else in the kjk folder.
    pub fn is_managed(&self, folder: &Path) -> bool {
        let roots = [self.root.clone(), self.projects.clone(), self.library()];
        let roots: Vec<PathBuf> = (roots.into_iter())
            .chain(self.user_downloads.clone())
            .collect();
        agent_guard::inside(folder, &roots).is_ok()
    }

    /// Whether the mod in `folder` is the player's own: in My mods, or in a
    /// folder that is not one of kjk's ([`Self::is_managed`]). A mod in the
    /// library or in the Downloads folder can come from somebody else.
    pub fn is_own(&self, folder: &Path) -> bool {
        let my_mods = std::slice::from_ref(&self.projects);
        agent_guard::inside(folder, my_mods).is_ok() || !self.is_managed(folder)
    }

    /// Whether `kjk mod init` may add files to the mod in `folder`. A mod in
    /// My mods, in the Downloads folder or in a folder of the player's is fine.
    /// kjk itself manages the library and every other file in the kjk folder.
    pub fn may_complete(&self, folder: &Path) -> bool {
        let is_in = |roots: &[PathBuf]| agent_guard::inside(folder, roots).is_ok();
        is_in(std::slice::from_ref(&self.projects)) || !is_in(&[self.root.clone(), self.library()])
    }

    /// `<kjk>/profiles`, the folder of the profiles.
    pub fn profiles(&self) -> PathBuf {
        self.root.join("profiles")
    }

    /// `<kjk>/profiles/<slug>.toml`.
    pub fn profile(&self, slug: &str) -> PathBuf {
        self.profiles().join(format!("{slug}.toml"))
    }

    /// `<kjk>/mods`.
    pub fn mods(&self) -> PathBuf {
        self.root.join("mods")
    }

    /// The library, one folder per mod and version. It is the folder that
    /// `mods.library` in `settings.json` names, when the player moved the
    /// library ([`crate::folders`]), or else `<kjk>/mods/library`. kjk reads
    /// the setting each time, because another program can move the library
    /// while this one runs.
    pub fn library(&self) -> PathBuf {
        self.moved_library()
            .unwrap_or_else(|| self.default_library())
    }

    /// `<kjk>/mods/library`, the library of a player who never moved it.
    pub fn default_library(&self) -> PathBuf {
        self.mods().join("library")
    }

    /// The library folder that the player chose, when it is not
    /// `<kjk>/mods/library`.
    pub fn moved_library(&self) -> Option<PathBuf> {
        let settings = crate::store::read_settings(self).ok()?;
        let folder = settings.get(crate::folders::LIBRARY_KEY)?.as_str()?;
        let folder = PathBuf::from(folder);
        (folder.is_absolute() && clean(&folder) != clean(&self.default_library())).then_some(folder)
    }

    /// `<kjk>/mods/old-libraries.json`, the folders that the library used
    /// before the player moved it. kjk points the profiles of the history at
    /// the library's current folder when it puts them back.
    pub fn old_libraries(&self) -> PathBuf {
        self.mods().join("old-libraries.json")
    }

    /// `<kjk>/mods/downloads`, where original archives are kept.
    pub fn downloads(&self) -> PathBuf {
        self.mods().join("downloads")
    }

    /// `<kjk>/mods/history`, one file per revision.
    pub fn history(&self) -> PathBuf {
        self.mods().join("history")
    }

    /// `<kjk>/mods/history/<rev>.json`.
    pub fn revision(&self, rev: u64) -> PathBuf {
        self.history().join(format!("{rev:08}.json"))
    }

    /// `<kjk>/mods/pending`, the plans that wait for approval.
    pub fn pending(&self) -> PathBuf {
        self.mods().join("pending")
    }

    /// `<kjk>/mods/pending/<id>.json`.
    pub fn plan(&self, id: &str) -> PathBuf {
        self.pending().join(format!("{id}.json"))
    }

    /// `<kjk>/mods/clients`, one file for each running `kjk mod mcp` and
    /// for the launcher's `kjk mod serve`.
    pub fn clients(&self) -> PathBuf {
        self.mods().join("clients")
    }

    /// `<kjk>/mods/playing`, one file for each game that a running kjk
    /// plays.
    pub fn playing(&self) -> PathBuf {
        self.mods().join("playing")
    }

    /// `<kjk>/mods/cache/scans/<slug>.json`, the last check of the profile
    /// that used the game install.
    pub fn scan(&self, slug: &str) -> PathBuf {
        self.cache().join("scans").join(format!("{slug}.json"))
    }

    /// `<kjk>/mods/README.md`, which points an AI to the `kjk-mods` skill.
    pub fn readme(&self) -> PathBuf {
        self.mods().join("README.md")
    }

    /// `<kjk>/mods/live.json`.
    pub fn live(&self) -> PathBuf {
        self.mods().join("live.json")
    }

    /// `<kjk>/mods/.lock`, the file of the advisory lock.
    pub fn lock(&self) -> PathBuf {
        self.mods().join(".lock")
    }

    /// `<kjk>/mods/.move.lock`, which a move of the library keeps until it
    /// ends.
    pub fn move_lock(&self) -> PathBuf {
        self.mods().join(".move.lock")
    }

    /// `<kjk>/mods/running.lock`, which a running game keeps a shared lock
    /// on.
    pub fn running(&self) -> PathBuf {
        self.mods().join("running.lock")
    }

    /// `<kjk>/mods/state.json`: the current revision and the undo and redo
    /// stacks.
    pub fn state(&self) -> PathBuf {
        self.mods().join("state.json")
    }

    /// `<kjk>/mods/.staging`, where archives are unpacked before they are
    /// checked. A library that the player moved has its own `.staging`
    /// folder, so that a new mod's files move into the library on the same
    /// disk.
    pub fn staging(&self) -> PathBuf {
        match self.moved_library() {
            Some(library) => library.join(".staging"),
            None => self.mods().join(".staging"),
        }
    }

    /// `<kjk>/mods/cache`, where file digests are kept between runs.
    pub fn cache(&self) -> PathBuf {
        self.mods().join("cache")
    }

    /// `<kjk>/mods/trials`, the pictures of `kjk mod preview` and
    /// `kjk mod try` ([`crate::trials`]).
    pub fn trials(&self) -> PathBuf {
        self.mods().join("trials")
    }

    /// The `settings.json` key of `game`'s active profile, such as
    /// `mods.profile.tsl`.
    pub fn active_key(game: Game) -> String {
        format!("{ACTIVE_KEY_PREFIX}{}", game.key())
    }

    /// The path of a profile file relative to the profiles folder, which is
    /// how a profile names a library folder. A profile then still works when
    /// the kjk folder moves.
    pub fn relative_to_profiles(&self, path: &Path) -> PathBuf {
        match path.strip_prefix(&self.root) {
            Ok(inside) => Path::new("..").join(inside),
            Err(_) => path.to_path_buf(),
        }
    }
}

/// `path` with each `.` left out and each `..` taking away the folder before
/// it, without asking the disk.
pub fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The home folder: `HOME`, or `USERPROFILE` on Windows.
fn home_folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    var("HOME")
        .or_else(|| var("USERPROFILE"))
        .map(PathBuf::from)
}

/// The player's Downloads folder: `XDG_DOWNLOAD_DIR` on Linux when the user
/// set one, else `Downloads` in the home folder.
fn downloads_folder() -> Option<PathBuf> {
    let home = home_folder()?;
    if cfg!(target_os = "linux") {
        // A Downloads folder that the user set but that an AI may not use
        // leaves the AI without one, rather than with the default.
        if let Some(value) = xdg_download_value(&home) {
            return downloads_in(&value, &home);
        }
    }
    downloads_inside(home.join("Downloads"), &home)
}

/// The value of `XDG_DOWNLOAD_DIR`: the variable, else the line of
/// `~/.config/user-dirs.dirs`, such as `XDG_DOWNLOAD_DIR="$HOME/Downloads"`.
fn xdg_download_value(home: &Path) -> Option<String> {
    if let Some(dir) = std::env::var_os("XDG_DOWNLOAD_DIR").filter(|dir| !dir.is_empty()) {
        return Some(dir.to_string_lossy().into_owned());
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from);
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
    let line = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
    Some(line.trim().trim_matches('"').to_string())
}

/// The Downloads folder that an `XDG_DOWNLOAD_DIR` value names, when an AI
/// may use it ([`downloads_inside`]). A value that starts with `$HOME` must
/// go on with `/` and a folder name. `xdg-user-dirs` writes a Downloads
/// folder that the user turned off as `$HOME/`, which names no folder.
pub fn downloads_in(value: &str, home: &Path) -> Option<PathBuf> {
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => {
            let rest = Path::new(rest.strip_prefix('/')?);
            if rest.as_os_str().is_empty() || !rest.is_relative() {
                return None;
            }
            home.join(rest)
        }
        None => PathBuf::from(value),
    };
    downloads_inside(path, home)
}

/// `path`, when an AI may use it as the Downloads folder. It must be an
/// absolute path without `..`, and it must not be the home folder `home` or
/// a folder that contains it, also after links are resolved. Otherwise an AI
/// could name every file of the player's home folder.
pub fn downloads_inside(path: PathBuf, home: &Path) -> Option<PathBuf> {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let plain = path.is_absolute()
        && !(path.components()).any(|part| part == std::path::Component::ParentDir);
    let holds_home = home.starts_with(&path) || real(home).starts_with(real(&path));
    (plain && !holds_home).then_some(path)
}
