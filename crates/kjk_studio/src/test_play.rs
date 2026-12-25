//! The mods of test play: the choice in the Play menu, the temporary profiles
//! that `kjk` starts with, and the way to the launcher.
//!
//! Test play changes no profile and none of the player's saves. It copies the
//! chosen profile into a temporary one, where the project is once and comes from
//! its own folder.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy_egui::egui;
use mod_manager::issues::game_name;
use mod_manager::{Error, Paths, store as mods};
use studio_core::launch;
use studio_core::{Project, TestPlayMode};
use vfs::Game;
use vfs::profile::{LayerKind, Profile};

use crate::state::EditorState;
use crate::ui::UiState;

/// How long the Play menu shows the same list of profiles.
const FRESH: Duration = Duration::from_secs(1);

/// The environment variable with which the launcher names itself.
const LAUNCHER_VAR: &str = "KJK_LAUNCHER";

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn manager() -> Result<Paths, String> {
    crate::run::paths().map_err(|why| why.full())
}

/// A profile of the mod manager.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    pub(crate) slug: String,
    pub(crate) name: String,
}

/// The profiles of the project's game.
#[derive(Clone, Debug, Default)]
pub(crate) struct Profiles {
    /// The slug of the profile that the player plays with.
    pub(crate) active: Option<String>,
    pub(crate) all: Vec<Listed>,
    /// Why test play cannot start with the mods that the player chose.
    pub(crate) problem: Option<String>,
}

impl Profiles {
    fn read(paths: &Paths, game: Game) -> Result<Profiles, Error> {
        let all = (mods::profile_slugs(paths).into_iter())
            .filter_map(|slug| {
                let profile = mods::read_profile(paths, &slug).ok()?;
                (profile.game == game).then_some(Listed {
                    slug,
                    name: profile.name,
                })
            })
            .collect();
        Ok(Profiles {
            active: active(paths, game)?,
            all,
            problem: None,
        })
    }

    fn name_of(&self, slug: &str) -> Option<&str> {
        let found = self.all.iter().find(|listed| listed.slug == slug);
        found.map(|listed| listed.name.as_str())
    }
}

/// The slug of the profile that the player plays `game` with.
fn active(paths: &Paths, game: Game) -> Result<Option<String>, Error> {
    let settings = mods::read_settings(paths)?;
    Ok(mods::active_in(&settings, game).filter(|slug| paths.profile(slug).is_file()))
}

/// The slug of the profile that test play of `project` uses, or nothing when it
/// uses none.
pub(crate) fn chosen_slug(project: &Project, paths: &Paths) -> Result<Option<String>, String> {
    match (&project.test_play, Game::from_key(&project.game)) {
        (TestPlayMode::BaseProfile(slug), _) => Ok(Some(slug.clone())),
        (TestPlayMode::ActiveProfile, Some(game)) => active(paths, game).map_err(|why| why.full()),
        _ => Ok(None),
    }
}

/// The profile that test play of `project` builds on. A player who has no
/// profile yet plays the game as it is installed.
fn base_profile(project: &Project) -> Result<Option<Profile>, String> {
    let game = Game::from_key(&project.game).ok_or("The project has no game.")?;
    match &project.test_play {
        TestPlayMode::ActiveProfile | TestPlayMode::BaseProfile(_) => {
            let paths = manager()?;
            Ok(Some(match chosen_slug(project, &paths)? {
                Some(slug) => read_chosen(&paths, &slug)?,
                None => Profile::stock("Default", game),
            }))
        }
        TestPlayMode::CleanInstall | TestPlayMode::WithInstallOverrides => Ok(None),
    }
}

fn read_chosen(paths: &Paths, slug: &str) -> Result<Profile, String> {
    let file = paths.profile(slug);
    if slug.contains(['/', '\\']) || !file.is_file() {
        return Err(format!(
            "The test-play profile \"{slug}\" does not exist. Choose another profile in the Play menu."
        ));
    }
    launch::read_base_profile(&file)
}

/// Writes the profile that Studio's window, a bake, an audit and the test of a
/// script use. It has the game, the mods that the project needs, and the
/// project. The other mods of the player are not in it, so that they change
/// neither a bake nor what Studio saves. A profile that the player chose by its
/// name is in it, because Studio then shows the levels of its mods too.
pub(crate) fn write_work_profile(project: &Project) -> Result<PathBuf, String> {
    let path = launch::work_profile_path(&project.id, var)?;
    launch::write_temp_profile(&path, &work_profile(project)?)
}

/// Writes that profile without the project, so that only the game and the lower
/// mods are in it.
pub(crate) fn write_lower_profile(project: &Project) -> Result<PathBuf, String> {
    let path = launch::work_profile_path(&project.id, var)?;
    let mut profile = work_profile(project)?;
    (profile.layers).retain(|layer| layer.path.as_deref() != Some(project.folder.as_path()));
    launch::write_temp_profile(
        &path.with_file_name(format!("{}-lower.toml", project.id)),
        &profile,
    )
}

fn work_profile(project: &Project) -> Result<Profile, String> {
    if project.test_play != TestPlayMode::ActiveProfile {
        return profile_of(project);
    }
    let mut alone = project.clone();
    alone.test_play = TestPlayMode::CleanInstall;
    profile_of(&alone)
}

/// Writes the profile that test play uses.
pub(crate) fn write_play_profile(project: &Project) -> Result<PathBuf, String> {
    let path = launch::temp_profile_path(&project.id, var)?;
    launch::write_temp_profile(&path, &profile_of(project)?)
}

/// The profile of test play. An error is a sentence for the player, which says
/// what is wrong with the mods that test play uses.
pub(crate) fn profile_of(project: &Project) -> Result<Profile, String> {
    let mut roots = Vec::new();
    if let Some(kjk) = store::kjk_folder(var) {
        roots.extend([kjk.join("mods"), kjk.join("profiles")]);
    }
    roots.extend(studio_core::projects_folder(var));
    let game = Game::from_key(&project.game).ok_or("The project has no game.")?;
    let mut required = launch::find_required_mods(&project.requires_mods, game, &roots);
    if required.len() < project.requires_mods.len()
        && let Ok(paths) = crate::run::paths()
        && let Ok(mut entries) = mod_manager::library::entries(&paths)
    {
        entries.retain(|entry| {
            entry.game.as_deref() == Some(game.key())
                && matches!(
                    LayerKind::parse(&entry.layer_kind),
                    Ok(LayerKind::ModFolder | LayerKind::KjkMod)
                )
        });
        // The newest version comes first, and the first one counts.
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.added));
        for entry in entries {
            (required.entry(entry.id.to_ascii_lowercase()))
                .or_insert_with(|| entry.content(&paths));
        }
    }
    let base = base_profile(project)?;
    launch::build_test_profile(project, base.as_ref(), &required)
}

/// The issues that the mods of test play have with `project`, as
/// `kjk mod issues --json` tells them. `full` runs that command for a profile.
///
/// When the player's profile has the project's folder, the issues are the ones
/// that the launcher shows for it. Otherwise kjk looks at the profile as test
/// play makes it, with the project in it. The player's profile can have another
/// copy of the mod, and test play does not use that copy.
pub(crate) fn issues(
    project: &Project,
    full: impl Fn(&str) -> Result<serde_json::Value, String>,
) -> Result<Vec<serde_json::Value>, String> {
    let paths = manager()?;
    let about = |issue: &serde_json::Value, layer: &str| {
        let mods = issue["mods"].as_array();
        mods.is_some_and(|mods| mods.iter().any(|name| name == layer))
    };
    if let Some(slug) = chosen_slug(project, &paths)?
        && let Some(layer) = launch::layer_of(&read_chosen(&paths, &slug)?, &project.folder)
    {
        let mut answer = full(&slug)?;
        let serde_json::Value::Array(found) = answer["items"].take() else {
            let why = answer["message"]
                .as_str()
                .unwrap_or("kjk could not check the profile.");
            return Err(why.to_string());
        };
        return Ok((found.into_iter())
            .filter(|issue| about(issue, &layer))
            .collect());
    }
    let profile = profile_of(project)?;
    let layer = launch::layer_of(&profile, &project.folder);
    let layer = layer.as_deref().unwrap_or(&project.id);
    let found = mod_manager::issues::offline(&profile, &paths);
    (found.iter().map(serde_json::to_value))
        .filter(|issue| !issue.as_ref().is_ok_and(|issue| !about(issue, layer)))
        .collect::<Result<_, _>>()
        .map_err(|why| why.to_string())
}

/// The mods of test play in words, such as `the active profile (Default)`.
pub(crate) fn shown(project: &Project) -> String {
    let name = |slug: &str| {
        let profile = manager().and_then(|paths| read_chosen(&paths, slug));
        profile.map_or_else(|_| slug.to_string(), |profile| profile.name)
    };
    match &project.test_play {
        TestPlayMode::ActiveProfile => {
            let slug = manager().and_then(|paths| chosen_slug(project, &paths));
            match slug {
                Ok(Some(slug)) => format!("the active profile ({})", name(&slug)),
                _ => "the active profile".to_string(),
            }
        }
        TestPlayMode::BaseProfile(slug) => format!("the profile \"{}\"", name(slug)),
        TestPlayMode::CleanInstall => "only the game and this project".to_string(),
        TestPlayMode::WithInstallOverrides => {
            "the game with its override folder and the Workshop".to_string()
        }
    }
}

/// The words of [`choose`] for the choices that are no profile by its name.
const ACTIVE: &str = "--active";
const GAME: &str = "--game";

/// Chooses the mods of test play by a word: [`ACTIVE`], [`GAME`], or the slug of
/// a profile. `active` and `game` mean the same as the first two when the
/// player has no profile of the project's game with that name. Answers with a
/// sentence.
pub(crate) fn choose(project: &mut Project, word: &str) -> Result<String, String> {
    let paths = manager()?;
    let profile = read_chosen(&paths, word);
    let of_other_game = (profile.as_ref()).is_ok_and(|found| found.game.key() != project.game);
    let there = paths.profile(word).is_file() && !of_other_game;
    let mode = match word {
        ACTIVE => TestPlayMode::ActiveProfile,
        GAME => TestPlayMode::CleanInstall,
        "active" if !there => TestPlayMode::ActiveProfile,
        "game" if !there => TestPlayMode::CleanInstall,
        slug if of_other_game => {
            return Err(format!("The profile {slug} is for another game."));
        }
        slug => {
            profile?;
            TestPlayMode::BaseProfile(slug.to_string())
        }
    };
    project.set_test_play(mode)?;
    Ok(format!("Test play uses {}.", shown(project)))
}

/// The Play menu: the ways to start the game, the mods of test play, and the
/// way to the launcher.
pub(crate) fn menu(ui: &mut egui::Ui, state: &mut EditorState, ui_state: &mut UiState) {
    use crate::keys::Action;
    ui.menu_button("Play", |ui| {
        for (label, command, action) in [
            ("Play", "play", Action::Play),
            ("Play here", "play here", Action::PlayHere),
            ("Walk without fights", "walk", Action::Walk),
        ] {
            let button = egui::Button::new(label).shortcut_text(state.keys.map.say(action));
            if ui.add(button).clicked() {
                state.pending_commands.push(command.to_string());
                ui.close();
            }
        }
        ui.separator();
        ui.label("Mods in test play");
        if let Some(word) = list(ui, &state.editor.project, ui_state) {
            state.pending_commands.push(format!("play profile {word}"));
        }
        ui.label(
            egui::RichText::new("Test play does not change your profiles or your saves.")
                .small()
                .color(crate::theme::INK_MUTED),
        );
        ui.separator();
        if ui
            .button("Manage mods")
            .on_hover_text("Open the kjk launcher on the mods of this profile.")
            .clicked()
        {
            state.pending_commands.push("ui mods".to_string());
            ui.close();
        }
    });
}

const OF_PROFILE: &str = "Test play uses the mods of this profile.";

/// The choices of the mods of test play. Answers with the word for [`choose`]
/// when the player picked one.
fn list(ui: &mut egui::Ui, project: &Project, ui_state: &mut UiState) -> Option<String> {
    let game = Game::from_key(&project.game)?;
    let old = (ui_state.profiles.as_ref()).is_none_or(|(read, _)| read.elapsed() > FRESH);
    if old {
        let found =
            manager().and_then(|paths| Profiles::read(&paths, game).map_err(|why| why.full()));
        let mut found = found.unwrap_or_else(|_| Profiles::default());
        found.problem = profile_of(project).err();
        ui_state.profiles = Some((Instant::now(), found));
    }
    let (_, profiles) = ui_state.profiles.as_ref()?;
    let mode = &project.test_play;
    let mut picked = None;
    let mut choice = |label: String, on: bool, word: &str, hint: &str| {
        if ui.radio(on, label).on_hover_text(hint).clicked() && !on {
            picked = Some(word.to_string());
        }
    };
    let active = profiles.active.as_deref();
    let name = active.and_then(|slug| profiles.name_of(slug));
    choice(
        name.map_or_else(
            || "Active profile".to_string(),
            |name| format!("Active profile ({name})"),
        ),
        *mode == TestPlayMode::ActiveProfile,
        ACTIVE,
        "Test play uses the mods that you play with.",
    );
    for Listed { slug, name } in &profiles.all {
        let on = matches!(mode, TestPlayMode::BaseProfile(chosen) if chosen == slug);
        choice(name.clone(), on, slug, OF_PROFILE);
    }
    if let TestPlayMode::BaseProfile(slug) = mode
        && profiles.name_of(slug).is_none()
    {
        let (label, hint) = unlisted(slug, game);
        choice(label, true, slug, hint);
    }
    choice(
        "Only the game".to_string(),
        *mode == TestPlayMode::CleanInstall,
        GAME,
        "Test play uses the game, this project and the mods that the project needs.",
    );
    if *mode == TestPlayMode::WithInstallOverrides {
        choice(
            "The game with its override folder".to_string(),
            true,
            "",
            "Test play also uses the game's override folder and the Workshop.",
        );
    }
    if let Some(problem) = &profiles.problem {
        ui.colored_label(crate::theme::ERROR, problem);
    }
    picked
}

/// The chosen profile `slug`, which is not one of the listed profiles of `game`,
/// and why.
fn unlisted(slug: &str, game: Game) -> (String, &'static str) {
    let paths = manager();
    let there = (paths.as_ref()).is_ok_and(|paths| paths.profile(slug).is_file());
    match paths.and_then(|paths| read_chosen(&paths, slug)) {
        // The list is up to a few seconds old, so the profile can be new.
        Ok(profile) if profile.game == game => (profile.name, OF_PROFILE),
        Ok(profile) => (
            format!("{slug} (for {})", game_name(profile.game)),
            "This profile is for another game.",
        ),
        Err(_) if there => (
            format!("{slug} (damaged)"),
            "kjk Studio cannot read this profile.",
        ),
        Err(_) => (format!("{slug} (deleted)"), "This profile was deleted."),
    }
}

/// The launcher's program: the one that [`LAUNCHER_VAR`] names, or the one that
/// the launcher wrote into `<kjk>/launcher.json`.
fn launcher(paths: &Paths) -> Option<PathBuf> {
    let from_var = std::env::var_os(LAUNCHER_VAR).map(PathBuf::from);
    let from_file = || {
        let text = std::fs::read_to_string(paths.root.join("launcher.json")).ok()?;
        let file: serde_json::Value = serde_json::from_str(&text).ok()?;
        Some(PathBuf::from(file.get("path")?.as_str()?))
    };
    (from_var.filter(|program| program.is_file()))
        .or_else(|| from_file().filter(|program| program.is_file()))
}

/// Opens the launcher on the mods of the profile that test play uses. Test play
/// with only the game has no profile, and the launcher then shows the active
/// one.
pub(crate) fn manage_mods(project: &Project) -> Result<String, String> {
    let paths = manager()?;
    let program = launcher(&paths).ok_or(
        "kjk Studio cannot find the kjk launcher. Start the kjk launcher once, and try again.",
    )?;
    let slug = match chosen_slug(project, &paths)? {
        Some(slug) => Some(slug),
        None => Game::from_key(&project.game)
            .and_then(|game| active(&paths, game).ok())
            .flatten(),
    };
    let mut start = std::process::Command::new(&program);
    start.args(["--mods", "--game", &project.game]);
    if let Some(slug) = slug {
        start.args(["--profile", &slug]);
    }
    mod_manager::studio::on_its_own(&mut start)
        .spawn()
        .map_err(|why| format!("{}: {why}", program.display()))?;
    Ok("Opening the kjk launcher.".to_string())
}
