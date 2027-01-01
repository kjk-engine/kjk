use std::path::{Path, PathBuf};

use crate::Game;
use crate::ja::BASE;
use crate::profile::Profile;

#[derive(Debug, Clone)]
pub struct Install {
    pub game: Game,
    /// The folder the player installed to.
    pub root: PathBuf,
    /// The folder the game reads its data from: `root` for KOTOR, the folder
    /// holding `base/` for Jedi Academy, `steamassets/` for TSL's Linux
    /// port, or a folder inside the `.app` bundle for a macOS port.
    pub data_root: PathBuf,
    pub source: Source,
    pub store: Store,
    /// Files and folders that tell builds apart, as found in `root` or
    /// `data_root` (lowercase).
    pub markers: Vec<&'static str>,
    /// Whether the Steam Workshop items the game loads are played
    /// (`workshop_items`); `KJK_WORKSHOP=off` plays the game folder alone.
    pub workshop: bool,
    /// Jedi Academy's mod folder, as `KJK_JA_MOD` names it (`MD`): a folder
    /// beside `base/` whose archives load after `base/`'s (`ja_mod_folder`).
    /// `None` for the KOTOR games and when nothing names one (Movie Duels'
    /// folder is then found by itself).
    pub ja_mod: Option<String>,
}

/// The variable that turns the Workshop items off (`off`, `0`, `no` or
/// `false`).
pub const WORKSHOP_VAR: &str = "KJK_WORKSHOP";

/// The variable naming Jedi Academy's mod folder (`MD`), beside `base/`.
pub const JA_MOD_VAR: &str = "KJK_JA_MOD";

/// Movie Duels' folder beside `base/`, lowercased: used without a setting
/// when it holds Movie Duels' archives (`movie_duels_in`).
pub const MOVIE_DUELS: &str = "md";

/// Whether a file name, in any case, is one of Movie Duels' archives
/// (`MD_Assets.pk3`, `md_hilts.PK3`). Detection and the archives' loading
/// (`ja::JaStack::open`) both go by this name, wherever the archives lie.
pub fn movie_duels_archive(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with("md_") && name.ends_with(".pk3")
}

/// Whether `folder` holds Movie Duels' archives (`movie_duels_archive`) at
/// its root.
fn movie_duels_in(folder: &Path) -> bool {
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            movie_duels_archive(&entry.file_name().to_string_lossy()) && entry.path().is_file()
        })
}

/// How much of Movie Duels an install has (`Install::movie_duels_found`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MovieDuels {
    /// No Movie Duels archives are read.
    Absent,
    /// Its archives are read, but none of them holds its characters'
    /// skeletons, or none holds its hilts. Each flag says whether that
    /// kind was found. Movie Duels comes in more than one download, and
    /// one of them may be missing, or an archive damaged.
    Incomplete { skeletons: bool, hilts: bool },
    /// Its archives hold its characters' skeletons and its hilts.
    Installed,
}

/// Whether an archive entry (lowercased) is one of Movie Duels'
/// characters' skeletons, which the stance sets are read from
/// (`models/players/_humanoid_kotor/_humanoid.gla`).
fn movie_duels_skeleton(name: &str) -> bool {
    name.strip_prefix("models/players/_humanoid_")
        .is_some_and(|rest| rest.ends_with("/_humanoid.gla"))
}

/// Whether an archive entry (lowercased) is a lightsaber file, which
/// names a hilt (`ext_data/sabers/vader.sab`).
fn hilt_file(name: &str) -> bool {
    name.starts_with("ext_data/sabers/") && name.ends_with(".sab")
}

/// The PK3 archives at `folder`'s root, sorted by name.
fn root_pk3s(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pk3"))
                && path.is_file()
        })
        .collect();
    found.sort();
    found
}

/// The most subscribed items the game asks Steam for (`LoadSteamMods`).
pub const MAX_WORKSHOP_ITEMS: usize = 30;

/// A Steam Workshop item the game loads: its id and its folder, laid out
/// like the game's data folder (`override/`, `modules/`, `dialog.tlk`, …).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkshopItem {
    pub id: u64,
    pub folder: PathBuf,
}

/// The Workshop items found for an install, and where their order came
/// from.
#[derive(Debug, Clone, Default)]
pub struct WorkshopItems {
    /// In load order, lowest first: the last one wins (`DirIndex::workshop`).
    pub items: Vec<WorkshopItem>,
    /// Steam's subscription list the order is read from, or `None` when
    /// none was found (the items are then in id order).
    pub order_from: Option<PathBuf>,
    /// The installed items past the game's limit (`MAX_WORKSHOP_ITEMS`),
    /// which the game does not load, in the same order.
    pub dropped: Vec<WorkshopItem>,
}

/// An installed Workshop item as a profile has it (`Install::workshop_in`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileWorkshopItem {
    pub item: WorkshopItem,
    /// Whether the profile has the item on.
    pub on: bool,
    /// Whether the game loads the item. An item that is on does not load
    /// while the profile's Workshop layer or `KJK_WORKSHOP` is off, or past
    /// the game's limit (`MAX_WORKSHOP_ITEMS`).
    pub loads: bool,
}

impl Install {
    /// The Steam Workshop items the game loads, in its load order: TSL's
    /// (K1's executable reads no Workshop items), unless `workshop` is off.
    pub fn workshop_items(&self) -> WorkshopItems {
        self.workshop_items_with(steam_roots)
    }

    pub(crate) fn workshop_items_with(&self, roots: fn() -> Vec<PathBuf>) -> WorkshopItems {
        if !self.workshop || !self.game.reads_workshop() {
            return WorkshopItems::default();
        }
        self.workshop_installed(roots)
    }

    /// The Workshop items that the game loads with `profile`, lowest first.
    pub fn workshop_items_for(&self, profile: &Profile) -> WorkshopItems {
        let mut items = self.workshop_items();
        if !profile.uses_workshop() {
            return WorkshopItems::default();
        }
        if profile.foundation.arranges_workshop() {
            let (loads, past): (Vec<_>, Vec<_>) = (self.workshop_in(profile).into_iter())
                .filter(|choice| choice.on)
                .partition(|choice| choice.loads);
            items.items = loads.into_iter().map(|choice| choice.item).collect();
            items.dropped = past.into_iter().map(|choice| choice.item).collect();
        }
        items
    }

    /// Every Workshop item that is installed for this game, in the order of
    /// `profile`, lowest first (`Profile::workshop_order`). The game loads at
    /// most the first `MAX_WORKSHOP_ITEMS` of the items that are on. KOTOR's
    /// executable reads no Workshop items, so KOTOR has none here.
    pub fn workshop_in(&self, profile: &Profile) -> Vec<ProfileWorkshopItem> {
        if !self.game.reads_workshop() {
            return Vec::new();
        }
        let WorkshopItems { items, dropped, .. } = self.workshop_installed(steam_roots);
        let first = items.len();
        let mut installed: Vec<WorkshopItem> = items.into_iter().chain(dropped).collect();
        let ids: Vec<u64> = installed.iter().map(|item| item.id).collect();
        let on = self.workshop && profile.uses_workshop();
        let mut room = match profile.foundation.arranges_workshop() {
            true => MAX_WORKSHOP_ITEMS,
            false => first,
        };
        (profile.workshop_order(&ids).into_iter())
            .filter_map(|switch| {
                let at = installed.iter().position(|item| item.id == switch.id)?;
                let fits = switch.on && room > 0;
                room -= usize::from(fits);
                Some(ProfileWorkshopItem {
                    item: installed.swap_remove(at),
                    on: switch.on,
                    loads: fits && on,
                })
            })
            .collect()
    }

    /// The Workshop items installed for this game in the library the
    /// install is in (`steamapps/workshop/content/<app id>/<item id>/`),
    /// whether Steam found it or a variable named a folder inside one.
    ///
    /// TSL asks Steam for the subscribed items (`GetSubscribedItems`, at
    /// most 30) and loads each installed one in that order so the last
    /// item wins (`LoadSteamMods`, `GetOverridePath`). Steam keeps that
    /// list in `userdata/<account>/ugc/<app id>_subscriptions.vdf`,
    /// numbered from 0 (newest subscription first); kjk reverses that into
    /// chronological order (oldest first, newest last, matching
    /// `GetSubscribedItems`), leaving out items disabled locally. Without
    /// the list, the installed items are taken in id order.
    fn workshop_installed(&self, roots: fn() -> Vec<PathBuf>) -> WorkshopItems {
        let Some(library) = self.steam_library() else {
            return WorkshopItems::default();
        };
        let app = self.game.steam_app_id();
        let content = library
            .join("steamapps/workshop/content")
            .join(app.to_string());
        let installed = |id: u64| {
            let folder = content.join(id.to_string());
            std::fs::read_dir(&folder)
                .is_ok_and(|mut dir| dir.next().is_some())
                .then_some(WorkshopItem { id, folder })
        };
        let (ids, order_from) = match subscriptions(&library, app, roots) {
            Some((list, subscribed)) => (subscribed, Some(list)),
            None => {
                let mut ids: Vec<u64> = std::fs::read_dir(&content)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
                    .collect();
                ids.sort();
                (ids, None)
            }
        };
        let past = ids.get(MAX_WORKSHOP_ITEMS..).unwrap_or(&[]);
        WorkshopItems {
            dropped: past.iter().filter_map(|id| installed(*id)).collect(),
            items: ids
                .into_iter()
                .take(MAX_WORKSHOP_ITEMS)
                .filter_map(installed)
                .collect(),
            order_from,
        }
    }

    /// How many files the game's `override/` folder has, with its folders.
    /// The files that a file browser leaves in a folder do not count.
    pub fn override_files(&self) -> usize {
        find_child(&self.data_root, "override")
            .and_then(|folder| crate::DirIndex::build(&folder).ok())
            .map_or(0, |files| {
                (files.iter())
                    .filter(|(key, _)| !crate::system_file(key.rsplit('/').next().unwrap_or(key)))
                    .count()
            })
    }

    /// The mod folder `ja_mod` names, found beside `base/` in any case: its
    /// lowercased name (the index's keys start with it) and its path; why
    /// not, when it names something else than a folder there. Named by
    /// nothing, Movie Duels' folder (`MOVIE_DUELS`) when it holds Movie
    /// Duels' archives. Without that folder, `base/` itself when a player
    /// copied Movie Duels' archives into it, as mods are often installed
    /// on Linux. Else `Ok(None)`. A mod folder that is not beside `base/`
    /// is looked for in OpenJK's own folder (`openjk_homes`) as well.
    pub fn ja_mod_folder(&self) -> Result<Option<(String, PathBuf)>, String> {
        self.ja_mod_folder_with(&openjk_homes())
    }

    /// `ja_mod_folder`, with `homes` as OpenJK's folders.
    pub fn ja_mod_folder_with(
        &self,
        homes: &[PathBuf],
    ) -> Result<Option<(String, PathBuf)>, String> {
        // The first folder `name` that `keep` takes: beside `base/`, else
        // in one of OpenJK's folders.
        let beside_or_home = |name: &str, keep: fn(&Path) -> bool| {
            std::iter::once(self.data_root.as_path())
                .chain(homes.iter().map(PathBuf::as_path))
                .find_map(|root| find_child(root, name).filter(|path| keep(path)))
        };
        let Some(name) = self.ja_mod.as_deref() else {
            if self.game != Game::JediAcademy {
                return Ok(None);
            }
            let in_base = || {
                find_child(&self.data_root, BASE)
                    .filter(|path| movie_duels_in(path))
                    .map(|path| (BASE.to_string(), path))
            };
            return Ok(beside_or_home(MOVIE_DUELS, movie_duels_in)
                .map(|path| (MOVIE_DUELS.to_string(), path))
                .or_else(in_base));
        };
        let plain = !name.is_empty()
            && !name.contains(['/', '\\', ':'])
            && name != "."
            && name != ".."
            && !name.eq_ignore_ascii_case("base");
        if !plain {
            return Err(format!(
                "{JA_MOD_VAR}={name:?}: not a folder name beside base/"
            ));
        }
        let lower = name.to_ascii_lowercase();
        match beside_or_home(&lower, Path::is_dir) {
            Some(path) => Ok(Some((lower, path))),
            None => Err(format!(
                "{JA_MOD_VAR}={name}: no such folder in {}",
                self.data_root.display()
            )),
        }
    }

    /// Whether the mod folder at `path` (`ja_mod_folder`) lies outside the
    /// data folder, in one of OpenJK's: the data folder's index then does
    /// not hold its files (`DirIndex::of_install`).
    pub fn outside_data_root(&self, path: &Path) -> bool {
        path.parent() != Some(self.data_root.as_path())
    }

    /// Whether Movie Duels is installed beside Jedi Academy and read, with
    /// its characters' skeletons and its hilts (`movie_duels_found`). Its
    /// hilts and stances are offered only then.
    pub fn movie_duels(&self) -> bool {
        self.movie_duels_found() == MovieDuels::Installed
    }

    /// How much of Movie Duels is read. Its archives are read when a mod
    /// folder is in use and it or `base/` holds Movie Duels' archives
    /// (`ja::JaStack::open`). They are then looked into for the two kinds
    /// of file kjk takes from them: a character's skeleton, which the
    /// stance sets need, and a hilt. An archive that cannot be opened
    /// counts as holding neither.
    pub fn movie_duels_found(&self) -> MovieDuels {
        let Ok(Some((folder, path))) = self.ja_mod_folder() else {
            return MovieDuels::Absent;
        };
        let base = find_child(&self.data_root, BASE);
        if !movie_duels_in(&path) && !base.as_deref().is_some_and(movie_duels_in) {
            return MovieDuels::Absent;
        }
        // What the stack reads after JA's own archives: Movie Duels'
        // archives in `base/`, then every archive of the mod folder.
        let mut archives: Vec<PathBuf> = base
            .iter()
            .flat_map(|base| root_pk3s(base))
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| movie_duels_archive(&name.to_string_lossy()))
            })
            .collect();
        if folder != BASE {
            archives.extend(root_pk3s(&path));
        }
        let (mut skeletons, mut hilts) = (false, false);
        for pk3 in archives
            .iter()
            .filter_map(|path| crate::ja::Pk3File::open(path).ok())
        {
            skeletons |= pk3
                .entries
                .iter()
                .any(|entry| movie_duels_skeleton(&entry.name));
            hilts |= pk3.entries.iter().any(|entry| hilt_file(&entry.name));
            if skeletons && hilts {
                return MovieDuels::Installed;
            }
        }
        MovieDuels::Incomplete { skeletons, hilts }
    }

    /// What a player is told when a mod folder is named or Movie Duels is
    /// found: where it is read from and for what, or why it is not.
    pub fn ja_mod_note(&self) -> Option<String> {
        let found = if self.ja_mod.is_some() {
            "named"
        } else {
            "found"
        };
        let state = self.movie_duels_found();
        // What is read from the folder, after the world: its hilts and
        // stances, or why they are not offered.
        let drawn = match state {
            MovieDuels::Incomplete { skeletons, hilts } => {
                let lacks = match (skeletons, hilts) {
                    (false, false) => {
                        "its characters' skeletons (models/players/_humanoid_*/_humanoid.gla) or its hilts (ext_data/sabers/*.sab)"
                    }
                    (false, true) => {
                        "its characters' skeletons (models/players/_humanoid_*/_humanoid.gla)"
                    }
                    _ => "its hilts (ext_data/sabers/*.sab)",
                };
                format!(
                    ". No Movie Duels archive that kjk could open holds {lacks}. Some of Movie Duels' archives are missing or damaged, so its stances and hilts are not offered"
                )
            }
            _ => ", the hilts and stances drawn from it".to_string(),
        };
        match self.ja_mod_folder() {
            Ok(None) => None,
            Ok(Some((folder, path))) if folder == BASE => Some(format!(
                "Movie Duels' archives found in {}: the world built from Jedi Academy's own archives alone{drawn}",
                path.display()
            )),
            Ok(Some((_, path))) => Some(format!(
                "mod folder {} {found}{}: the world built from base/ alone{drawn}",
                path.display(),
                if state == MovieDuels::Absent {
                    ""
                } else {
                    " (Movie Duels)"
                }
            )),
            Err(why) => Some(format!("{why}; base/ alone is played")),
        }
    }

    /// The Steam library the install is in.
    fn steam_library(&self) -> Option<PathBuf> {
        match &self.source {
            Source::SteamLibrary(library) => Some(library.clone()),
            _ => self
                .root
                .parent()
                .filter(|common| {
                    common
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case("common"))
                })
                .and_then(Path::parent)
                .filter(|apps| {
                    apps.file_name().is_some_and(|name| {
                        name.to_string_lossy().eq_ignore_ascii_case("steamapps")
                    })
                })
                .and_then(Path::parent)
                .map(Path::to_path_buf),
        }
    }

    /// What a player is told when Workshop items are installed for this
    /// game: the items played with `profile`, in load order (the last one
    /// wins), or why they are not.
    pub fn workshop_note(&self, profile: Option<&Profile>) -> Option<String> {
        self.workshop_note_with(profile, steam_roots)
    }

    pub(crate) fn workshop_note_with(
        &self,
        profile: Option<&Profile>,
        roots: fn() -> Vec<PathBuf>,
    ) -> Option<String> {
        let numbers = |items: &[WorkshopItem]| -> Vec<String> {
            items.iter().map(|item| item.id.to_string()).collect()
        };
        let arranged = profile.filter(|profile| {
            self.workshop && profile.uses_workshop() && profile.foundation.arranges_workshop()
        });
        if let Some(profile) = arranged {
            let all = self.workshop_in(profile);
            let ids = |loads: bool| {
                let ids: Vec<String> = (all.iter())
                    .filter(|choice| choice.loads == loads)
                    .map(|choice| choice.item.id.to_string())
                    .collect();
                match ids.is_empty() {
                    true => "none".to_string(),
                    false => ids.join(", "),
                }
            };
            return (!all.is_empty()).then(|| {
                format!(
                    "Steam Workshop items loaded in the profile's order, the last winning: {}; not loaded: {}",
                    ids(true),
                    ids(false)
                )
            });
        }
        let installed = self.workshop_installed(roots);
        let ids = numbers(&installed.items);
        if ids.is_empty() {
            return None;
        }
        let items = format!(
            "{} Steam Workshop item{}",
            ids.len(),
            if ids.len() == 1 { "" } else { "s" }
        );
        let ids = ids.join(", ");
        Some(if !self.game.reads_workshop() {
            format!(
                "{items} not loaded ({ids}): {} reads no Workshop items",
                self.game.key()
            )
        } else if !self.workshop {
            format!("{items} not loaded ({ids}): {WORKSHOP_VAR} is off")
        } else if profile.is_some_and(|profile| !profile.uses_workshop()) {
            format!("{items} not loaded ({ids}): the Workshop is off in the profile")
        } else {
            let order = match installed.order_from {
                Some(_) => "in Steam's subscription order",
                None => "in id order (no Steam subscription list found)",
            };
            let dropped = if installed.dropped.is_empty() {
                String::new()
            } else {
                let past = numbers(&installed.dropped);
                format!(
                    "; {} more not loaded, past the game's limit of {MAX_WORKSHOP_ITEMS}: {}",
                    past.len(),
                    past.join(", ")
                )
            };
            format!("{items} loaded, the last winning, {order}: {ids}{dropped}")
        })
    }
}

/// The subscribed items of `app` in chronological order (oldest first,
/// newest last, so the newest subscription wins), without the ones
/// disabled locally, and the list they were read from: the account's that
/// `appworkshop_<app>.acf` says subscribed them, else the newest list.
/// Steam keeps the lists in its own folder (`userdata/`): the library
/// itself when it has one, else one of this OS's Steam folders (the
/// library is a second one).
fn subscriptions(
    library: &Path,
    app: u32,
    other_roots: fn() -> Vec<PathBuf>,
) -> Option<(PathBuf, Vec<u64>)> {
    let acf = library.join(format!("steamapps/workshop/appworkshop_{app}.acf"));
    let subscriber = std::fs::read_to_string(acf).ok().and_then(|text| {
        let tree = keyvalues(&text);
        let workshop = get(&tree, "appworkshop")?.block()?;
        get(workshop, "workshopitemdetails")?
            .block()?
            .iter()
            .find_map(|(_, item)| {
                let id = get(item.block()?, "subscribedby")?.text()?;
                (!id.is_empty() && id != "0").then(|| id.to_string())
            })
    });
    let mut roots = Vec::new();
    if library.join("userdata").is_dir() {
        roots.push(library.to_path_buf());
    }
    for root in other_roots() {
        if !roots.iter().any(|known| same_dir(known, &root)) {
            roots.push(root);
        }
    }
    let mut lists: Vec<(PathBuf, String)> = roots
        .iter()
        .flat_map(|root| {
            std::fs::read_dir(root.join("userdata"))
                .into_iter()
                .flatten()
        })
        .flatten()
        .map(|account| {
            let list = account.path().join(format!("ugc/{app}_subscriptions.vdf"));
            (list, account.file_name().to_string_lossy().into_owned())
        })
        .filter(|(list, _)| list.is_file())
        .collect();
    lists.sort_by_key(|(list, account)| {
        let modified = std::fs::metadata(list)
            .and_then(|meta| meta.modified())
            .ok();
        (Some(account) == subscriber.as_ref(), modified)
    });
    let (list, _) = lists.pop()?;
    let tree = keyvalues(&std::fs::read_to_string(&list).ok()?);
    let mut entries: Vec<(Option<u64>, u64, u64)> = get(&tree, "subscribedfiles")?
        .block()?
        .iter()
        .filter_map(|(number, entry)| {
            let entry = entry.block()?;
            let field = |name: &str| get(entry, name).and_then(Value::text);
            let id = field("publishedfileid")?.parse().ok()?;
            let time = field("time_subscribed").and_then(|s| s.parse().ok());
            (field("disabled_locally") != Some("1")).then_some((time, number.parse().ok()?, id))
        })
        .collect();
    // `<app>_subscriptions.vdf` is numbered newest-first (`"0"` newest),
    // while `GetSubscribedItems` returns oldest-first (newest last, highest
    // priority in `GetOverridePath`). Sort oldest-first using
    // `time_subscribed` when every entry carries it, else reverse the VDF
    // numbering.
    let all_have_time = entries.iter().all(|(time, _, _)| time.is_some());
    entries.sort_by(|(t_a, n_a, _), (t_b, n_b, _)| {
        if all_have_time {
            t_a.cmp(t_b).then_with(|| n_b.cmp(n_a))
        } else {
            n_b.cmp(n_a)
        }
    });
    Some((list, entries.into_iter().map(|(_, _, id)| id).collect()))
}

/// A Valve KeyValues value: a quoted text, or a block of named values.
#[derive(Debug)]
enum Value {
    Text(String),
    Block(Vec<(String, Value)>),
}

impl Value {
    fn text(&self) -> Option<&str> {
        match self {
            Value::Text(text) => Some(text),
            Value::Block(_) => None,
        }
    }

    fn block(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Block(entries) => Some(entries),
            Value::Text(_) => None,
        }
    }
}

/// The first value named `key` (in any case) in `block`.
fn get<'a>(block: &'a [(String, Value)], key: &str) -> Option<&'a Value> {
    block
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(key))
        .map(|(_, value)| value)
}

/// Reads a text KeyValues file (`.vdf`, `.acf`): quoted names and texts,
/// `\\`-escaped, and `{ … }` blocks. What does not parse ends the block.
fn keyvalues(text: &str) -> Vec<(String, Value)> {
    let mut tokens = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '{' | '}' => tokens.push(c.to_string()),
            '"' => {
                let mut token = String::from('"');
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => token.extend(chars.next()),
                        c => token.push(c),
                    }
                }
                tokens.push(token);
            }
            _ => {}
        }
    }
    fn block(tokens: &mut std::slice::Iter<String>) -> Vec<(String, Value)> {
        let mut entries = Vec::new();
        while let Some(name) = tokens.next().and_then(|token| token.strip_prefix('"')) {
            let value = match tokens.next().map(String::as_str) {
                Some("{") => Value::Block(block(tokens)),
                Some(text) if text.starts_with('"') => Value::Text(text[1..].to_string()),
                _ => break,
            };
            entries.push((name.to_string(), value));
        }
        entries
    }
    block(&mut tokens.iter())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// Named by an environment or `.env` variable.
    Env(&'static str),
    /// Found in a Steam library.
    SteamLibrary(PathBuf),
    /// Found at a GOG default location.
    GogDefault,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Store {
    Steam,
    Gog,
    Unknown,
}

/// A folder that was named or looked like an install, and why it is not one.
#[derive(Debug, Clone)]
pub struct Refusal {
    pub game: Game,
    pub path: PathBuf,
    pub source: Source,
    pub reason: String,
}

#[derive(Debug, Clone, Default)]
pub struct Discovery {
    pub installs: Vec<Install>,
    pub refusals: Vec<Refusal>,
}

impl Discovery {
    pub fn get(&self, game: Game) -> Option<&Install> {
        self.installs.iter().find(|install| install.game == game)
    }

    /// Why the last folder looked at for `game` is not an install of it.
    pub fn refusal(&self, game: Game) -> Option<&Refusal> {
        self.refusals
            .iter()
            .rev()
            .find(|refusal| refusal.game == game)
    }
}

/// Finds one install per game. A variable (`KJK_KOTOR1`, …) wins; a variable
/// that names something other than that game is a refusal, with no fallback,
/// so a wrong path is never silently replaced by another install. Without a
/// variable, Steam libraries are searched, then GOG's default folders.
/// `KJK_WORKSHOP=off` leaves the installs' Workshop items out;
/// `KJK_JA_MOD` names Jedi Academy's mod folder.
pub fn discover(var: impl Fn(&str) -> Option<String>) -> Discovery {
    let mut discovery = Discovery::default();
    let steam_libraries = steam_libraries();
    for game in Game::ALL {
        if let Some(path) = var(game.env_var()).filter(|path| !path.trim().is_empty()) {
            let source = Source::Env(game.env_var());
            match probe(game, Path::new(path.trim()), source.clone()) {
                Ok(install) => discovery.installs.push(install),
                Err(reason) => discovery.refusals.push(Refusal {
                    game,
                    path: PathBuf::from(path.trim()),
                    source,
                    reason,
                }),
            }
            continue;
        }
        let steam = steam_libraries.iter().map(|library| {
            (
                library
                    .join("steamapps")
                    .join("common")
                    .join(steam_folder(game)),
                Source::SteamLibrary(library.clone()),
            )
        });
        let gog = gog_defaults(game)
            .into_iter()
            .map(|path| (path, Source::GogDefault));
        for (path, source) in steam.chain(gog) {
            if !path.is_dir() {
                continue;
            }
            match probe(game, &path, source.clone()) {
                Ok(install) => {
                    discovery.installs.push(install);
                    break;
                }
                Err(reason) => discovery.refusals.push(Refusal {
                    game,
                    path,
                    source,
                    reason,
                }),
            }
        }
    }
    let workshop = var(WORKSHOP_VAR).is_none_or(|value| {
        !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "off" | "0" | "no" | "false"
        )
    });
    let ja_mod = var(JA_MOD_VAR)
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty());
    for install in &mut discovery.installs {
        install.workshop = workshop;
        if install.game == Game::JediAcademy {
            install.ja_mod = ja_mod.clone();
        }
    }
    discovery
}

/// `path` as an install of `game`, or why it is not one: the check
/// `discover` makes of every folder, for a folder a person picks.
pub fn install_at(game: Game, path: &Path) -> Result<Install, String> {
    probe(game, path, Source::Env(game.env_var()))
}

/// Names directly inside `dir`, lowercased; folders get a trailing `/`.
fn listing(dir: &Path) -> Result<Vec<String>, String> {
    let entries = std::fs::read_dir(dir).map_err(|error| format!("cannot read folder: {error}"))?;
    let mut names = Vec::new();
    for entry in entries.flatten() {
        let mut name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            name.push('/');
        }
        names.push(name);
    }
    Ok(names)
}

fn find_child(dir: &Path, lowercase_name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case(lowercase_name)
            .then(|| entry.path())
    })
}

/// Whether Jedi Academy's `base/` holds its lightsaber files, in a loose
/// `ext_data/sabers/` folder or in one of its PK3 archives. Jedi Outcast's
/// `base/` also has an `assets0.pk3`, but Jedi Outcast has no lightsaber
/// files, so this check tells the two games apart. kjk reads its sabers
/// from these files, and a session cannot start without them.
fn holds_sabers(base: &Path) -> bool {
    let loose = find_child(base, "ext_data").and_then(|ext| find_child(&ext, "sabers"));
    if loose.is_some() {
        return true;
    }
    std::fs::read_dir(base)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pk3"))
        })
        .filter_map(|path| crate::ja::Pk3File::open(&path).ok())
        .any(|pk3| {
            pk3.entries
                .iter()
                .any(|entry| entry.name.starts_with("ext_data/sabers/"))
        })
}

/// What the setup screen and the log say of a Jedi Outcast folder picked as
/// Jedi Academy.
pub(crate) const OUTCAST: &str = "This folder contains Star Wars Jedi Knight II: Jedi Outcast. \
     kjk needs Star Wars Jedi Knight: Jedi Academy, which is a different game. \
     Choose the folder that Jedi Academy is installed in.";

/// What they say of a folder that looks like Jedi Academy but whose files
/// have no lightsabers.
pub(crate) const NO_SABERS: &str = "The Jedi Academy files in this folder have no lightsabers. \
     kjk needs a complete install of Star Wars Jedi Knight: Jedi Academy. \
     Choose the folder that Jedi Academy is installed in.";

/// Whether `name` (lowercased) is one of Jedi Outcast's programs, `jk2sp`
/// or `jk2mp`, with or without `.exe`.
fn is_outcast_program(name: &str) -> bool {
    matches!(name.split('.').next(), Some("jk2sp" | "jk2mp"))
}

/// Where the macOS ports keep their data inside the `.app` bundle: Aspyr's
/// KOTOR in `Contents/Assets`, its TSL in `Contents/GameData`, and Jedi
/// Academy's `base/` directly in `Contents`.
const BUNDLE_DATA: &[&str] = &["Contents/Assets", "Contents/GameData", "Contents"];

/// The folders that may hold the game's data, in order: `root`, its
/// `GameData/`, its `steamassets/`, then the data folders of the `.app`
/// bundle that `root` is or directly contains. The native Linux port of TSL
/// on Steam keeps its data in `steamassets/`.
fn data_candidates(root: &Path) -> Vec<PathBuf> {
    let is_bundle = |path: &Path| {
        path.extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("app"))
    };
    let mut bundles: Vec<PathBuf> = if is_bundle(root) {
        vec![root.to_path_buf()]
    } else {
        std::fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| is_bundle(path) && path.is_dir())
            .collect()
    };
    bundles.sort();
    std::iter::once(root.to_path_buf())
        .chain(find_child(root, "gamedata"))
        .chain(find_child(root, "steamassets"))
        .chain(
            bundles
                .iter()
                .flat_map(|bundle| BUNDLE_DATA.iter().map(|data| bundle.join(data))),
        )
        .filter(|path| path.is_dir())
        .collect()
}

fn probe(game: Game, root: &Path, source: Source) -> Result<Install, String> {
    let names = listing(root)?;
    let has = |name: &str| names.iter().any(|found| found == name);
    let candidates = data_candidates(root);

    let (data_root, data_names) = match game {
        Game::Kotor1 | Game::Kotor2 => {
            let required = ["chitin.key", "dialog.tlk", "modules/"];
            let Some((data_root, data_names)) = candidates.into_iter().find_map(|dir| {
                let data_names = listing(&dir).ok()?;
                required
                    .iter()
                    .all(|name| data_names.iter().any(|found| found == name))
                    .then_some((dir, data_names))
            }) else {
                let missing: Vec<&str> = required.into_iter().filter(|name| !has(name)).collect();
                return Err(format!(
                    "not a KOTOR install: missing {}",
                    missing.join(", ")
                ));
            };
            let data_has = |name: &str| data_names.iter().any(|found| found == name);
            let is_tsl = if has("swkotor2.exe") {
                true
            } else if has("swkotor.exe") {
                false
            } else {
                data_has("streamvoice/")
            };
            let found = if is_tsl { Game::Kotor2 } else { Game::Kotor1 };
            if found != game {
                return Err(format!(
                    "this is a {} install, not {}",
                    found.key(),
                    game.key()
                ));
            }
            (data_root, data_names)
        }
        Game::JediAcademy => {
            let data_root = candidates
                .into_iter()
                .find(|dir| find_child(dir, "base").is_some())
                .ok_or("not a Jedi Academy install: no base/, GameData/base/ or app bundle")?;
            let base = find_child(&data_root, "base").expect("checked above");
            if find_child(&base, "assets0.pk3").is_none() {
                return Err("not a Jedi Academy install: base/ has no assets0.pk3".into());
            }
            let data_names = listing(&data_root)?;
            if !holds_sabers(&base) {
                let outcast = names
                    .iter()
                    .chain(&data_names)
                    .any(|name| is_outcast_program(name));
                return Err(if outcast { OUTCAST } else { NO_SABERS }.into());
            }
            (data_root, data_names)
        }
    };

    let store = if names.iter().any(|name| name.starts_with("goggame-")) {
        Store::Gog
    } else if has("steam_api.dll")
        || names.iter().any(|name| name.ends_with("_install.vdf"))
        || matches!(source, Source::SteamLibrary(_))
    {
        Store::Steam
    } else {
        Store::Unknown
    };

    let markers = MARKERS
        .iter()
        .copied()
        .filter(|marker| has(marker) || data_names.iter().any(|found| found == *marker))
        .collect();

    Ok(Install {
        game,
        root: root.to_path_buf(),
        data_root,
        source,
        store,
        markers,
        workshop: true,
        ja_mod: None,
    })
}

/// Top-level names worth reporting because they differ between builds. On
/// this machine: TSL's Aspyr-updated Steam build has `steam_api.dll` and
/// `cloudsaves/`; K1 has `patch.erf` and `rims/`.
const MARKERS: &[&str] = &[
    "swkotor.exe",
    "swkotor2.exe",
    "jediacademy.exe",
    "steam_api.dll",
    "cloudsaves/",
    "patch.erf",
    "rims/",
    "texturepacks/",
    "streamvoice/",
    "streamwaves/",
];

fn steam_folder(game: Game) -> &'static str {
    match game {
        Game::Kotor1 => "swkotor",
        Game::Kotor2 => "Knights of the Old Republic II",
        Game::JediAcademy => "Jedi Academy",
    }
}

/// GOG's default install folders. Not verified on a GOG install yet.
fn gog_defaults(game: Game) -> Vec<PathBuf> {
    let folder = match game {
        Game::Kotor1 => "Star Wars - KotOR",
        Game::Kotor2 => "Star Wars - KotOR2",
        Game::JediAcademy => "Star Wars Jedi Knight - Jedi Academy",
    };
    if cfg!(windows) {
        vec![
            Path::new(r"C:\GOG Games").join(folder),
            Path::new(r"C:\Program Files (x86)\GOG Galaxy\Games").join(folder),
        ]
    } else {
        Vec::new()
    }
}

/// OpenJK's folder for a player's own files and mods on Linux and the
/// BSDs: `$XDG_DATA_HOME/openjk`, else `~/.local/share/openjk`. A player
/// who plays Movie Duels through OpenJK may have installed it there rather
/// than beside `base/`. There is none on macOS and Windows.
fn openjk_homes() -> Vec<PathBuf> {
    if cfg!(any(windows, target_os = "macos")) {
        return Vec::new();
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")));
    data.map(|data| data.join("openjk"))
        .into_iter()
        .filter(|home| home.is_dir())
        .collect()
}

/// Parse the Steam install path from `reg query HKCU\Software\Valve\Steam /v SteamPath` output.
#[cfg(any(windows, feature = "probes"))]
pub(crate) fn parse_reg_steam_path(output: &str) -> Option<PathBuf> {
    for line in output.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .strip_prefix("SteamPath")
            .or_else(|| trimmed.strip_prefix("steampath"))
        else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(after_type) = rest
            .strip_prefix("REG_SZ")
            .or_else(|| rest.strip_prefix("REG_EXPAND_SZ"))
        else {
            continue;
        };
        let value = after_type.trim();
        if !value.is_empty() {
            return Some(PathBuf::from(value));
        }
    }
    None
}

#[cfg(windows)]
fn windows_registry_steam_path() -> Option<PathBuf> {
    use std::os::windows::process::CommandExt;
    use std::sync::OnceLock;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    static CACHED: OnceLock<Option<PathBuf>> = OnceLock::new();
    CACHED
        .get_or_init(|| {
            let output = std::process::Command::new("reg")
                .args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            parse_reg_steam_path(&String::from_utf8_lossy(&output.stdout))
        })
        .clone()
}

/// This OS's Steam folders that exist.
fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if cfg!(windows) {
        #[cfg(windows)]
        if let Some(reg_path) = windows_registry_steam_path() {
            roots.push(reg_path);
        }
        roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
        roots.push(PathBuf::from(r"C:\Program Files\Steam"));
    } else if let Some(home) = std::env::home_dir() {
        if cfg!(target_os = "macos") {
            roots.push(home.join("Library/Application Support/Steam"));
        } else {
            roots.push(home.join(".steam/steam"));
            roots.push(home.join(".local/share/Steam"));
            roots.push(home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"));
            // Ubuntu's Snap package of Steam.
            roots.push(home.join("snap/steam/common/.local/share/Steam"));
        }
    }
    let mut unique: Vec<PathBuf> = Vec::new();
    for root in roots {
        if root.is_dir() && !unique.iter().any(|known| same_dir(known, &root)) {
            unique.push(root);
        }
    }
    unique
}

/// Steam roots for this OS, then every library listed in their
/// `steamapps/libraryfolders.vdf`. The save editor also looks in them for
/// the original games' saves.
pub fn steam_libraries() -> Vec<PathBuf> {
    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in steam_roots() {
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        let listed = std::fs::read_to_string(vdf)
            .map(|text| library_paths(&text))
            .unwrap_or_else(|_| Vec::new());
        for library in std::iter::once(root).chain(listed) {
            if !libraries.iter().any(|known| same_dir(known, &library)) {
                libraries.push(library);
            }
        }
    }
    libraries
}

/// The libraries' `"path"` values of a `libraryfolders.vdf`.
fn library_paths(vdf: &str) -> Vec<PathBuf> {
    let tree = keyvalues(vdf);
    let Some(Value::Block(libraries)) = get(&tree, "libraryfolders") else {
        return Vec::new();
    };
    libraries
        .iter()
        .filter_map(|(_, library)| get(library.block()?, "path")?.text())
        .map(PathBuf::from)
        .collect()
}

fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
