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
        Some(paths)
    }

    /// The paths of the kjk folder `root`.
    pub fn at(root: impl Into<PathBuf>) -> Paths {
        let root = root.into();
        Paths {
            settings: root.join("settings.json"),
            projects: root.join("studio").join("projects"),
            root,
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

    /// `<kjk>/mods/pending`, the plans that wait for approval (milestone M2).
    pub fn pending(&self) -> PathBuf {
        self.mods().join("pending")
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
