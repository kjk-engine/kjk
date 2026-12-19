//! The mod service's files on disk (plan section 5.4). Every path sits in
//! the kjk folder (`store::kjk_folder`).

use std::path::{Path, PathBuf};

use vfs::Game;

/// The kjk folder and the mod service's files in it.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// the home folder.
    pub user_downloads: Option<PathBuf>,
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
            paths.user_downloads = Some(PathBuf::from(downloads));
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

    /// `<kjk>/mods/library`, one folder per mod and version.
    pub fn library(&self) -> PathBuf {
        self.mods().join("library")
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
    /// checked.
    pub fn staging(&self) -> PathBuf {
        self.mods().join(".staging")
    }

    /// `<kjk>/mods/cache`, where file digests are kept between runs.
    pub fn cache(&self) -> PathBuf {
        self.mods().join("cache")
    }

    /// The `settings.json` key of `game`'s active profile, such as
    /// `mods.profile.tsl`.
    pub fn active_key(game: Game) -> String {
        format!("mods.profile.{}", game.key())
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

/// The player's Downloads folder: `XDG_DOWNLOAD_DIR` on Linux when the user
/// set one, else `Downloads` in the home folder.
fn downloads_folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    let home = var("HOME")
        .or_else(|| var("USERPROFILE"))
        .map(PathBuf::from)?;
    if cfg!(target_os = "linux")
        && let Some(found) = xdg_download_dir(&home)
    {
        return Some(found);
    }
    Some(home.join("Downloads"))
}

/// The Downloads folder that `~/.config/user-dirs.dirs` names, such as
/// `XDG_DOWNLOAD_DIR="$HOME/Downloads"`.
fn xdg_download_dir(home: &Path) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("XDG_DOWNLOAD_DIR").filter(|dir| !dir.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map_or_else(|| home.join(".config"), PathBuf::from);
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
    let line = text
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?;
    let value = line.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    path.is_absolute().then_some(path)
}
