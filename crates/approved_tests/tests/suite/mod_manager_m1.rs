//! The mod manager's service, importer and text commands on a temporary kjk
//! folder, without a game install (plan sections 5, 8.2, 9.2 and 25). The
//! tests at the end open synthetic installs through the game crate, which
//! only the `rig` feature links.

use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use mod_manager::bus::DEFAULT_ACTOR;
use mod_manager::import::{self, Limits, ModKind};
use mod_manager::issues::{self, Issue, Severity};
use mod_manager::serve::{self, Out};
use mod_manager::{
    Caller, Computer, ErrorCode, Games, ModCommand, Paths, Place, Reply, Request, Service, Target,
    fsio, live, query, slug, store, text,
};
use serde_json::{Value, json};
use vfs::Game;
use vfs::profile::{LayerKind, OrderRule, Profile};

/// A new empty folder for one test, removed again when the test ends.
pub(crate) struct Temp(pub(crate) PathBuf);

impl Temp {
    pub(crate) fn new(name: &str) -> Temp {
        // The program says this at its start. Without it, a game that a test
        // opens has no vehicles and no star systems of kjk, and the check
        // refuses a mod that uses them.
        #[cfg(feature = "rig")]
        kjk_game::installs::set_engine(kjk::engine().clone());
        let dir = std::env::temp_dir().join(format!("kjk-m1-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("makes the test folder");
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Writes each file of `files` under `root`.
pub(crate) fn write_files(root: &Path, files: &[(&str, &[u8])]) {
    for (rel, bytes) in files {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().expect("a parent folder")).expect("makes a folder");
        fs::write(&path, bytes).expect("writes a file");
    }
}

/// Writes a zip archive at `path` with `entries`.
pub(crate) fn zip_of(path: &Path, entries: &[(&str, &[u8])]) {
    let mut writer = zip::ZipWriter::new(fs::File::create(path).expect("makes the zip"));
    for (name, bytes) in entries {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .expect("starts an entry");
        writer.write_all(bytes).expect("writes an entry");
    }
    writer.finish().expect("finishes the zip");
}

/// The `mod.toml` of a KOTOR II mod `id` that requires `requires`.
fn manifest(id: &str, requires: &[&str]) -> String {
    let requires: Vec<String> = requires.iter().map(|id| format!("{id:?}")).collect();
    format!(
        "[mod]\nid = {id:?}\nname = {id:?}\nversion = \"1.0.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n\n[requires]\nmods = [{}]\n",
        requires.join(", ")
    )
}

/// The number of entries in `dir`, or 0 when it does not exist.
fn entries_in(dir: &Path) -> usize {
    fs::read_dir(dir).map_or(0, |dir| dir.count())
}

/// A kjk folder with the Default profile of KOTOR II, and two plain mods
/// `alpha` and `beta` in a downloads folder next to it. Both mods ship
/// `override/appearance.2da` with different bytes.
pub(crate) struct Kjk {
    pub(crate) temp: Temp,
    pub(crate) service: Service,
}

pub(crate) fn kjk(name: &str) -> Kjk {
    let temp = Temp::new(name);
    let mut paths = Paths::at(temp.0.join("kjk"));
    // An AI may name the test's downloads folder.
    paths.user_downloads = Some(temp.0.join("downloads"));
    // The tests must not depend on the games of the computer they run on.
    paths.games = Games::Fixed(Computer::default());
    store::ensure_defaults(&paths, &[Game::Kotor2]).expect("makes the Default profile");
    for (folder, text) in [("alpha", "a"), ("beta", "b")] {
        write_files(
            &temp.0.join("downloads").join(folder),
            &[("override/appearance.2da", text.as_bytes())],
        );
    }
    Kjk {
        temp,
        service: Service::new(paths),
    }
}

impl Kjk {
    pub(crate) fn paths(&self) -> &Paths {
        &self.service.paths
    }

    pub(crate) fn download(&self, name: &str) -> PathBuf {
        self.temp.0.join("downloads").join(name)
    }

    /// A request from a person about the active KOTOR II profile.
    pub(crate) fn request(&self, commands: Vec<ModCommand>) -> Request {
        Request {
            commands,
            target: Target {
                profile: None,
                game: Some("tsl".into()),
            },
            actor: Some(DEFAULT_ACTOR.into()),
            expect_rev: None,
            dry_run: false,
            caller: Caller::Person,
            session: None,
        }
    }

    pub(crate) fn apply(&self, request: Request) -> mod_manager::Result<Reply> {
        self.service.apply(&request, &mut |_| {})
    }

    pub(crate) fn send(
        &self,
        commands: Vec<ModCommand>,
        person: bool,
        expect_rev: Option<u64>,
    ) -> mod_manager::Result<Reply> {
        self.apply(Request {
            caller: if person { Caller::Person } else { Caller::Ai },
            expect_rev,
            ..self.request(commands)
        })
    }

    pub(crate) fn run(&self, commands: Vec<ModCommand>) -> Reply {
        self.send(commands, true, None)
            .expect("the request applies")
    }

    pub(crate) fn add(&self, name: &str) -> Reply {
        self.run(vec![add(self.download(name))])
    }

    fn profile_of(&self, slug: &str) -> Profile {
        store::read_profile(self.paths(), slug).expect("reads the profile")
    }

    pub(crate) fn profile(&self) -> Profile {
        self.profile_of("default-tsl")
    }

    pub(crate) fn mods(&self) -> Vec<(String, bool)> {
        self.profile()
            .layers
            .iter()
            .filter(|layer| !layer.kind.is_foundation())
            .map(|layer| (layer.name.clone(), layer.enabled))
            .collect()
    }

    pub(crate) fn library_len(&self) -> usize {
        query::library(self.paths(), false)
            .expect("lists the library")
            .len()
    }

    fn active(&self) -> Option<String> {
        let settings = store::read_settings(self.paths()).expect("reads the settings");
        store::active_in(&settings, Game::Kotor2)
    }
}

pub(crate) fn add(path: impl Into<PathBuf>) -> ModCommand {
    ModCommand::Add {
        path: path.into(),
        option: None,
        off: false,
        at: Default::default(),
    }
}

pub(crate) fn disable(name: &str) -> ModCommand {
    ModCommand::Disable { name: name.into() }
}

fn keep(first: &str, then: &str) -> ModCommand {
    ModCommand::Keep {
        first: first.into(),
        then: then.into(),
    }
}

fn names(list: &[(&str, bool)]) -> Vec<(String, bool)> {
    list.iter()
        .map(|(name, on)| (name.to_string(), *on))
        .collect()
}

#[test]
fn default_profile_loads_what_no_profile_loads() {
    let kjk = kjk("default");
    let profile = kjk.profile();
    assert!(profile.is_stock_equivalent());
    assert_eq!(profile.name, "Default");
    assert_eq!(kjk.active().as_deref(), Some("default-tsl"));
}

#[test]
fn commands_change_the_profile_and_repeat_without_change() {
    let kjk = kjk("commands");
    // A new mod's files are still in staging when kjk checks the profile
    // for the reply, so the check must not call them missing (M109).
    for (name, rev) in [("alpha", 1), ("beta", 2)] {
        let reply = kjk.add(name);
        assert_eq!(reply.rev, rev);
        let codes: Vec<&str> = reply.issues_added.iter().map(|issue| issue.code).collect();
        assert!(!codes.contains(&"M109"), "{name}: {codes:?}");
    }
    assert_eq!(kjk.mods(), names(&[("alpha", true), ("beta", true)]));

    // The same folder again is the same library entry, so nothing changes.
    let again = kjk.add("alpha");
    assert!(!again.changed);
    assert_eq!(again.rev, 2);
    assert_eq!(again.results[0]["already_in_library"], true);
    assert_eq!(kjk.library_len(), 2);

    let steps: [(ModCommand, &[(&str, bool)]); 4] = [
        (disable("beta"), &[("alpha", true), ("beta", false)]),
        (disable("BETA"), &[("alpha", true), ("beta", false)]),
        (
            ModCommand::Move {
                name: "beta".into(),
                to: Place::Top,
            },
            &[("beta", false), ("alpha", true)],
        ),
        (
            ModCommand::Move {
                name: "beta".into(),
                to: Place::After("alpha".into()),
            },
            &[("alpha", true), ("beta", false)],
        ),
    ];
    let mut rev = 2;
    for (command, want) in steps {
        let reply = kjk.run(vec![command.clone()]);
        rev += u64::from(reply.changed);
        assert_eq!(reply.rev, rev, "{command:?}");
        assert_eq!(kjk.mods(), names(want), "{command:?}");
    }
    let listing = query::list(&kjk.service, &kjk.request(Vec::new()).target).expect("lists");
    let from_library = listing.mods.iter().filter(|row| row.library.is_some());
    assert_eq!(from_library.count(), 2);
}

#[test]
fn undo_and_redo_walk_the_history() {
    let kjk = kjk("undo");
    kjk.add("alpha");
    let added = kjk.profile();
    kjk.run(vec![disable("alpha")]);
    let disabled = kjk.profile();

    assert_eq!(kjk.run(vec![ModCommand::Undo]).rev, 3);
    assert_eq!(kjk.profile(), added);
    assert_eq!(kjk.run(vec![ModCommand::Redo]).rev, 4);
    assert_eq!(kjk.profile(), disabled);
    kjk.run(vec![ModCommand::Undo]);
    kjk.run(vec![ModCommand::Undo]);
    assert!(kjk.mods().is_empty());

    // A new change clears the changes that redo could apply again.
    kjk.add("beta");
    let refused = kjk
        .send(vec![ModCommand::Redo], true, None)
        .expect_err("nothing to redo");
    assert_eq!(refused.code, ErrorCode::BadRequest);

    let restored = kjk.run(vec![ModCommand::Restore { rev: 2 }]);
    assert!(restored.changed);
    assert_eq!(kjk.profile(), disabled);
    let history = query::history(kjk.paths(), 6).expect("reads the history");
    assert_eq!(history[0].rev, restored.rev);
    assert_eq!(history[0].actor, DEFAULT_ACTOR);
    // The launcher shows these sentences too, so both programs use the same.
    let said: Vec<&str> = history.iter().map(|one| &one.summary[..]).collect();
    assert_eq!(said[0], "Restored the profiles to revision 2.");
    assert_eq!(
        said[2..],
        [
            "Undid a change.",
            "Undid a change.",
            "Redid a change.",
            "Undid a change."
        ]
    );

    // Restoring the state that already is changes nothing.
    let same = kjk.run(vec![ModCommand::Restore { rev: restored.rev }]);
    assert!(!same.changed);
    assert_eq!(same.rev, restored.rev);
}

#[test]
fn a_stale_revision_is_refused() {
    let kjk = kjk("rev");
    kjk.add("alpha");
    let refused = kjk
        .send(vec![disable("alpha")], true, Some(0))
        .expect_err("revision 0 is stale");
    assert_eq!(refused.code, ErrorCode::RevConflict);
    assert_eq!(refused.current_rev, Some(1));
    assert!(kjk.send(vec![disable("alpha")], true, Some(1)).is_ok());
}

#[test]
fn a_batch_applies_whole_or_not_at_all() {
    let kjk = kjk("batch");
    kjk.add("alpha");
    let before = kjk.profile();
    let refused = kjk
        .send(
            vec![
                disable("alpha"),
                ModCommand::Enable {
                    name: "gamma".into(),
                },
            ],
            true,
            None,
        )
        .expect_err("gamma is not in the profile");
    assert_eq!(refused.code, ErrorCode::ModNotFound);
    assert_eq!(kjk.profile(), before);

    let reply = kjk.run(vec![
        ModCommand::Add {
            path: kjk.download("beta"),
            option: None,
            off: true,
            at: Default::default(),
        },
        ModCommand::Move {
            name: "beta".into(),
            to: Place::Before("alpha".into()),
        },
    ]);
    assert_eq!(reply.rev, 2);
    assert_eq!(kjk.mods(), names(&[("beta", false), ("alpha", true)]));
}

#[test]
fn a_locked_profile_refuses_changes_that_no_person_sent() {
    let kjk = kjk("lock");
    kjk.add("alpha");
    assert!(
        kjk.send(vec![ModCommand::Lock { on: true }], false, None)
            .is_ok()
    );
    let refused = kjk
        .send(vec![disable("alpha")], false, None)
        .expect_err("locked");
    assert_eq!(refused.code, ErrorCode::ProfileLocked);
    // A dry run of a locked profile is refused too.
    let dry = kjk
        .apply(Request {
            caller: Caller::Ai,
            dry_run: true,
            ..kjk.request(vec![disable("alpha")])
        })
        .expect_err("locked");
    assert_eq!(dry.code, ErrorCode::ProfileLocked);
    let unlock = kjk
        .send(vec![ModCommand::Lock { on: false }], false, None)
        .expect_err("locked");
    assert_eq!(unlock.code, ErrorCode::ProfileLocked);
    assert!(kjk.send(vec![disable("alpha")], true, None).is_ok());
    let delete = kjk
        .send(
            vec![ModCommand::LibraryDelete {
                key: "alpha".into(),
            }],
            false,
            None,
        )
        .expect_err("only a person deletes files");
    assert_eq!(delete.code, ErrorCode::PersonOnly);
}

#[test]
fn profiles_are_made_used_and_deleted() {
    let kjk = kjk("profiles");
    let paths = kjk.paths();
    let made = kjk.run(vec![ModCommand::ProfileCopy {
        from: "default-tsl".into(),
        name: "Big mods!".into(),
    }]);
    assert_eq!(made.results[0]["profile"], "big-mods");
    kjk.run(vec![ModCommand::ProfileUse {
        slug: "big-mods".into(),
    }]);
    assert_eq!(kjk.active().as_deref(), Some("big-mods"));

    let refused = kjk
        .send(
            vec![ModCommand::ProfileDelete {
                slug: "big-mods".into(),
            }],
            true,
            None,
        )
        .expect_err("the active profile stays");
    assert_eq!(refused.code, ErrorCode::BadRequest);
    kjk.run(vec![
        ModCommand::ProfileUse {
            slug: "default-tsl".into(),
        },
        ModCommand::ProfileDelete {
            slug: "big-mods".into(),
        },
    ]);
    assert!(!paths.profile("big-mods").exists());
    kjk.run(vec![ModCommand::Undo]);
    assert!(paths.profile("big-mods").exists());
    assert_eq!(kjk.active().as_deref(), Some("big-mods"));
    assert!(paths.live().is_file());
}

/// Review finding 6: a request that does not apply leaves the library as it
/// was. That covers a dry run, a stale revision and a locked profile.
#[test]
fn failed_requests_leave_the_library_untouched() {
    for case in ["dry run", "stale revision", "locked"] {
        let kjk = kjk(&format!("untouched-{}", case.replace(' ', "-")));
        kjk.add("alpha");
        if case == "locked" {
            kjk.run(vec![ModCommand::Lock { on: true }]);
        }
        let before = (kjk.library_len(), kjk.profile());
        let request = Request {
            dry_run: case == "dry run",
            expect_rev: (case == "stale revision").then_some(0),
            caller: if case == "locked" {
                Caller::Ai
            } else {
                Caller::Person
            },
            ..kjk.request(vec![add(kjk.download("beta"))])
        };
        match kjk.apply(request) {
            Ok(reply) => assert!(reply.dry_run && reply.changed, "{case}"),
            Err(error) => assert!(
                matches!(
                    error.code,
                    ErrorCode::RevConflict | ErrorCode::ProfileLocked
                ),
                "{case}: {error:?}"
            ),
        }
        assert_eq!((kjk.library_len(), kjk.profile()), before, "{case}");
        assert_eq!(entries_in(&kjk.paths().staging()), 0, "{case}");
    }
}

/// Review finding 3: an archive named like a part of the game becomes a mod
/// of its own, and the part of the game stays as it was.
#[test]
fn an_archive_named_like_the_game_folders_is_a_mod_of_its_own() {
    let kjk = kjk("foundation-names");
    for (file, id) in [
        ("Override.zip", "override-mod"),
        ("install.zip", "install-mod"),
    ] {
        // Each archive has its own content, because the library keeps one
        // entry for the same content.
        let archive = kjk.download(file);
        zip_of(&archive, &[("appearance.2da", file.as_bytes())]);
        let reply = kjk.run(vec![add(&archive)]);
        assert_eq!(reply.results[0]["mod"], id, "{file}");
    }
    let profile = kjk.profile();
    for kind in [LayerKind::Install, LayerKind::Override] {
        let layer = (profile.layers.iter())
            .find(|layer| layer.kind == kind)
            .expect("the part of the game is still there");
        assert_eq!(layer.path, None, "{kind:?}");
    }
    assert_eq!(
        kjk.mods(),
        names(&[("override-mod", true), ("install-mod", true)])
    );
}

/// Review finding 9: a profile needs a name of at most 64 characters, and
/// its slug stays short and free.
#[test]
fn profile_names_need_text_and_slugs_stay_short() {
    let kjk = kjk("names");
    let new = |name: &str| ModCommand::ProfileNew {
        name: name.into(),
        game: "tsl".into(),
        from: None,
    };
    let long: String = "A very long profile name ".repeat(3)[..mod_manager::bus::NAME_MAX].into();
    let refused = [
        new("   "),
        new(&format!("{long}x")),
        ModCommand::ProfileCopy {
            from: "default-tsl".into(),
            name: String::new(),
        },
        ModCommand::ProfileRename {
            slug: "default-tsl".into(),
            name: " ".into(),
        },
    ];
    for command in refused {
        let refused = kjk
            .send(vec![command.clone()], true, None)
            .expect_err("no usable name");
        assert_eq!(refused.code, ErrorCode::BadRequest, "{command:?}");
    }
    let slugs: Vec<String> = (0..2)
        .map(|_| {
            let reply = kjk.run(vec![new(&long)]);
            reply.results[0]["profile"]
                .as_str()
                .expect("a slug")
                .to_string()
        })
        .collect();
    assert_ne!(slugs[0], slugs[1]);
    for slug in &slugs {
        assert!(slug.len() <= slug::MAX_LEN && slug::is_slug(slug), "{slug}");
    }
}

/// Review finding 10: a library delete sees the profiles of its own
/// request, and the same key twice deletes once.
#[test]
fn library_deletes_see_the_whole_request() {
    let kjk = kjk("library-delete");
    let key = kjk.add("alpha").results[0]["library"]
        .as_str()
        .expect("a library key")
        .to_string();
    kjk.run(vec![ModCommand::Remove {
        name: "alpha".into(),
    }]);
    let delete = || ModCommand::LibraryDelete { key: key.clone() };
    // A copy made in the same request still uses the mod.
    kjk.run(vec![add(kjk.download("alpha"))]);
    let refused = kjk
        .send(
            vec![
                ModCommand::ProfileCopy {
                    from: "default-tsl".into(),
                    name: "Copy".into(),
                },
                ModCommand::Remove {
                    name: "alpha".into(),
                },
                delete(),
            ],
            true,
            None,
        )
        .expect_err("the copy uses the mod");
    assert_eq!(refused.code, ErrorCode::BadRequest);
    assert_eq!(kjk.library_len(), 1);

    kjk.run(vec![ModCommand::Remove {
        name: "alpha".into(),
    }]);
    let reply = kjk.run(vec![delete(), delete()]);
    assert_eq!(reply.results[1]["changed"], false);
    assert_eq!(kjk.library_len(), 0);
}

/// Review finding 10: the Default profile is made only for a game that has
/// no active profile, so undoing its delete works.
#[test]
fn a_deleted_default_profile_stays_deleted() {
    let kjk = kjk("defaults");
    kjk.run(vec![
        ModCommand::ProfileNew {
            name: "Mine".into(),
            game: "tsl".into(),
            from: None,
        },
        ModCommand::ProfileUse {
            slug: "mine".into(),
        },
        ModCommand::ProfileDelete {
            slug: "default-tsl".into(),
        },
    ]);
    store::ensure_defaults(kjk.paths(), &[Game::Kotor2]).expect("checks the defaults");
    assert!(!kjk.paths().profile("default-tsl").exists());
    kjk.run(vec![ModCommand::Undo]);
    assert!(kjk.paths().profile("default-tsl").exists());
    assert_eq!(kjk.active().as_deref(), Some("default-tsl"));
}

/// Review finding 2: the game's settings save keeps the mods keys that
/// `kjk profile use` wrote while the game ran.
#[test]
fn a_game_settings_save_keeps_the_active_profile() {
    let kjk = kjk("settings");
    let paths = kjk.paths();
    kjk.run(vec![
        ModCommand::ProfileNew {
            name: "Mine".into(),
            game: "tsl".into(),
            from: None,
        },
        ModCommand::ProfileUse {
            slug: "mine".into(),
        },
    ]);
    // The game read the settings before the change, so its own copy may
    // still name the old profile.
    let game_copy = [("graphics.fov", "70"), ("mods.profile.tsl", "default-tsl")];
    for count in [1, 2] {
        let values = game_copy[..count]
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        store::write_game_settings(Some(paths), &paths.settings, &values)
            .expect("saves the settings");
        assert_eq!(kjk.active().as_deref(), Some("mine"));
        let settings = store::read_settings(paths).expect("reads the settings");
        assert_eq!(settings["graphics.fov"], json!("70"));
    }
}

/// Review finding 8: `add` takes a library entry by its key or its ID.
#[test]
fn add_takes_a_library_entry() {
    let kjk = kjk("library-add");
    let key = kjk.add("alpha").results[0]["library"]
        .as_str()
        .expect("a library key")
        .to_string();
    for (name, path) in [("By key", key.as_str()), ("By id", "alpha")] {
        let slug = kjk
            .run(vec![ModCommand::ProfileNew {
                name: name.into(),
                game: "tsl".into(),
                from: None,
            }])
            .results[0]["profile"]
            .as_str()
            .expect("a slug")
            .to_string();
        let reply = kjk
            .apply(Request {
                target: Target {
                    profile: Some(slug.clone()),
                    game: None,
                },
                ..kjk.request(vec![add(path)])
            })
            .expect(path);
        assert_eq!(reply.results[0]["already_in_library"], true, "{path}");
        let profile = kjk.profile_of(&slug);
        assert!(
            profile.layers.iter().any(|layer| layer.name == "alpha"),
            "{path}"
        );
    }
    assert_eq!(kjk.library_len(), 1);
}

/// Review finding 12: `prefer` in one direction and then in the other shows
/// the file again in the mod that is preferred.
#[test]
fn prefer_works_in_both_directions() {
    let kjk = kjk("prefer");
    kjk.add("alpha");
    kjk.add("beta");
    let hidden = |kjk: &Kjk| -> Vec<Vec<String>> {
        kjk.profile()
            .layers
            .iter()
            .filter(|layer| !layer.kind.is_foundation())
            .map(|layer| layer.hidden_files.clone())
            .collect()
    };
    let prefer = |name: &str| ModCommand::Prefer {
        name: name.into(),
        file: "appearance.2da".into(),
    };
    kjk.run(vec![prefer("alpha")]);
    assert_eq!(
        hidden(&kjk),
        [Vec::new(), vec!["override/appearance.2da".to_string()]]
    );
    kjk.run(vec![prefer("beta")]);
    assert_eq!(hidden(&kjk), [Vec::<String>::new(), Vec::new()]);
}

/// "Keep this order" saves an order rule and ignores the warnings that
/// the later mod replaces files of the earlier mod, until either mod changes
/// (plan sections 8.2 and 8.3).
#[test]
fn keeping_an_order_hides_its_warnings_until_a_mod_changes() {
    let kjk = kjk("keep");
    kjk.add("alpha");
    kjk.add("beta");
    // Each warning as its code and its mods. The last one names the two mods
    // in the other order, so it is about the other order.
    let all = [
        "M202 alpha,beta",
        "M208 alpha,beta",
        "M207 alpha,beta",
        "M202 beta,alpha",
    ];
    let shown = |kjk: &Kjk| -> Vec<String> {
        let mut found: Vec<Issue> = Vec::from(all.map(|key| {
            let (code, mods) = key.split_once(' ').expect("a code and mods");
            Issue {
                code,
                severity: Severity::Warning,
                title: String::new(),
                body: String::new(),
                mods: mods.split(',').map(String::from).collect(),
                paused: None,
                files: vec!["appearance.2da".into()],
                path: None,
                error: None,
                fixes: Vec::new(),
            }
        }));
        issues::drop_ignored(&kjk.profile(), &mut found);
        (found.iter())
            .map(|issue| format!("{} {}", issue.code, issue.mods.join(",")))
            .collect()
    };
    assert_eq!(shown(&kjk), all);

    let from_json: ModCommand =
        serde_json::from_value(json!({ "cmd": "keep", "first": "alpha", "then": "beta" }))
            .expect("reads the JSON command");
    assert_eq!(from_json, keep("alpha", "beta"));
    let reply = kjk.run(vec![from_json]);
    assert!(reply.changed);
    let manager = kjk.profile().manager;
    assert_eq!(
        manager.order_rules,
        [OrderRule {
            first: "alpha".into(),
            then: "beta".into(),
        }]
    );
    let codes: Vec<&str> = manager
        .ignored
        .iter()
        .map(|ignored| ignored.code.as_str())
        .collect();
    assert_eq!(codes, issues::ORDER_WARNINGS);
    assert_eq!(shown(&kjk), ["M207 alpha,beta", "M202 beta,alpha"]);

    // The same order again changes nothing, in either spelling.
    for line in ["keep beta after alpha", "keep alpha before beta"] {
        let again = kjk.run(vec![text::parse(line).expect(line)]);
        assert!(!again.changed, "{line}");
        assert_eq!(again.rev, reply.rev, "{line}");
    }
    // kjk refuses an order that the list does not have, a mod beside
    // itself, a part of the game and a missing mod.
    for (first, then) in [
        ("beta", "alpha"),
        ("alpha", "alpha"),
        ("override", "beta"),
        ("alpha", "gamma"),
    ] {
        let refused = kjk.send(vec![keep(first, then)], true, None);
        assert!(refused.is_err(), "{first} {then}");
    }

    // A new version of beta is a change, so every warning comes back.
    write_files(
        &kjk.download("beta"),
        &[("override/extra.2da", b"new".as_slice())],
    );
    assert!(kjk.add("beta").changed);
    assert_eq!(shown(&kjk), all);
}

/// Review finding 14: a change of the active profile while kjk runs
/// applies on the next start, and `live.json` says that kjk runs.
#[test]
fn a_profile_change_while_kjk_runs_waits_for_the_next_start() {
    let kjk = kjk("running");
    let running = live::Running::hold(kjk.paths()).expect("takes the running lock");
    let live_json: Value = fsio::read_json(&kjk.paths().live())
        .expect("reads live.json")
        .expect("live.json exists");
    assert_eq!(live_json["running"], true);
    let reply = kjk.run(vec![
        ModCommand::ProfileNew {
            name: "Mine".into(),
            game: "tsl".into(),
            from: None,
        },
        ModCommand::ProfileUse {
            slug: "mine".into(),
        },
    ]);
    assert!(reply.applies_on_next_start);
    drop(running);
    let live_json: Value = fsio::read_json(&kjk.paths().live())
        .expect("reads live.json")
        .expect("live.json exists");
    assert_eq!(live_json["running"], false);
}

/// Review finding 7: a cycle of requirements pauses the last mod of the
/// cycle. The other mod of the cycle then misses its requirement and pauses
/// too, and every mod outside the cycle still loads.
#[test]
fn a_requirement_cycle_pauses_only_its_mods() {
    let entry = |index: usize, id: &str, requires: &[&str]| record::ModEntry {
        manifest: record::ModManifest::from_toml(&manifest(id, requires)).expect("a manifest"),
        root: PathBuf::from(id),
        profile_index: Some(index),
    };
    let entries = [
        entry(0, "first", &["second"]),
        entry(1, "second", &["first"]),
        entry(2, "other", &[]),
    ];
    let (solved, pauses) = record::solve_order_pausing(
        &entries,
        Some(Game::Kotor2),
        &approved_tests::engine(Some(Game::Kotor2)),
    );
    let paused: Vec<Option<usize>> = pauses.iter().map(|pause| pause.entry).collect();
    assert_eq!(paused, [Some(1), Some(0)]);
    let ids: Vec<&str> = solved
        .mods
        .iter()
        .map(|solved| solved.manifest.id.as_str())
        .collect();
    assert_eq!(ids, ["other"]);
}

/// Review finding 7: a mod whose `mod.toml` cannot be read pauses, and the
/// other mods of the profile still count.
#[test]
fn a_broken_manifest_pauses_only_its_mod() {
    let kjk = kjk("broken-manifest");
    let good = kjk.download("good");
    write_files(&good, &[("mod.toml", manifest("good", &[]).as_bytes())]);
    kjk.run(vec![add(&good)]);
    let broken = kjk.download("broken");
    write_files(&broken, &[("override/appearance.2da", b"x")]);
    kjk.run(vec![add(&broken)]);
    // The manifest breaks after the mod is in the profile.
    let layer = (kjk.profile().layers.into_iter())
        .find(|layer| layer.name == "broken")
        .expect("the broken mod");
    let folder = kjk.paths().profiles().join(layer.path.expect("a path"));
    fs::write(folder.join("mod.toml"), "not toml [").expect("breaks the manifest");
    let found = mod_manager::issues::offline(&kjk.profile(), kjk.paths());
    let paused: Vec<&str> = found
        .iter()
        .filter_map(|issue| issue.paused.as_deref())
        .collect();
    assert_eq!(paused, ["broken"]);
}

#[test]
fn the_importer_detects_each_kind_of_mod() {
    /// The files of one test archive, each a name and its bytes.
    type Entries<'a> = &'a [(&'a str, &'a [u8])];
    let temp = Temp::new("kinds");
    let paths = Paths::at(temp.0.join("kjk"));
    let cases: [(&str, Entries, ModKind, Option<Game>, usize); 3] = [
        (
            "patch.zip",
            &[
                (
                    "Cool Mod/tslpatchdata/changes.ini",
                    b"[Settings]\nLookupGameNumber=2\n",
                ),
                ("Cool Mod/TSLPatcher.exe", b"MZ"),
            ],
            ModKind::TslPatch,
            Some(Game::Kotor2),
            1,
        ),
        (
            "plain.zip",
            &[
                ("Plain/Override/101per.git", b"x"),
                ("Plain/readme.txt", b"hi"),
            ],
            ModKind::PlainFiles,
            Some(Game::Kotor2),
            0,
        ),
        (
            "k1.zip",
            &[("override/tar_m02aa_x.utc", b"x")],
            ModKind::PlainFiles,
            Some(Game::Kotor1),
            0,
        ),
    ];
    for (name, entries, kind, game, options) in cases {
        let archive = temp.0.join(name);
        zip_of(&archive, entries);
        let found = import::inspect(&paths, &archive, Limits::default(), &mut |_| {}).expect(name);
        assert_eq!(
            (found.kind, found.game, found.options.len()),
            (kind, game, options),
            "{name}"
        );
        assert!(found.root.starts_with(paths.staging()));
    }
}

/// Review findings 4, 5 and 9: the importer refuses archives and folders
/// that leave their folder, pass a limit, have the same path twice in
/// another case, or use a name that Windows cannot keep.
#[test]
fn the_importer_refuses_unsafe_archives_and_folders() {
    let temp = Temp::new("unsafe");
    let paths = Paths::at(temp.0.join("kjk"));
    let archive = |name: &str, entries: &[(&str, &[u8])]| {
        let path = temp.0.join(name);
        zip_of(&path, entries);
        path
    };
    let tiny = |files: u64, file_bytes: u64| Limits {
        files,
        file_bytes,
        ..Limits::default()
    };
    let folder = temp.0.join("folder-mod");
    write_files(
        &folder,
        &[("override/a.2da", b"a"), ("override/b.2da", b"b")],
    );
    let manifest_folder = temp.0.join("reserved-id");
    write_files(
        &manifest_folder,
        &[("mod.toml", manifest("con", &[]).as_bytes())],
    );
    let rar = temp.0.join("mod.rar");
    fs::write(&rar, b"Rar!").expect("writes a rar");
    let cases = [
        (
            archive("evil.zip", &[("../escape.txt", b"x")]),
            Limits::default(),
            ErrorCode::PathDenied,
            "",
        ),
        (
            archive("big.zip", &[("override/a.2da", &[0u8; 4096])]),
            tiny(100, 1536),
            ErrorCode::ArchiveInvalid,
            "One file can have at most 1.5 KB, and all files together can have at most 8 GB.",
        ),
        (
            rar,
            Limits::default(),
            ErrorCode::ArchiveInvalid,
            "then add the unpacked folder.",
        ),
        (
            archive(
                "case.zip",
                &[("override/a.2da", b"a"), ("Override/A.2DA", b"b")],
            ),
            Limits::default(),
            ErrorCode::PathDenied,
            "",
        ),
        (
            archive("shape.zip", &[("override", b"a"), ("override/a.2da", b"b")]),
            Limits::default(),
            ErrorCode::PathDenied,
            "",
        ),
        (
            archive("device.zip", &[("override/con.2da", b"a")]),
            Limits::default(),
            ErrorCode::PathDenied,
            "",
        ),
        (
            archive(
                "many.zip",
                &[("a.2da", b"a"), ("b.2da", b"b"), ("c.2da", b"c")],
            ),
            tiny(2, 1024),
            ErrorCode::ArchiveInvalid,
            "The archive or folder has more than 2 files and folders.",
        ),
        (
            folder,
            tiny(2, 1024),
            ErrorCode::ArchiveInvalid,
            "The archive or folder has more than 2 files and folders.",
        ),
        (
            manifest_folder,
            Limits::default(),
            ErrorCode::ArchiveInvalid,
            "The mod's ID \"con\" cannot name a folder on every system",
        ),
    ];
    for (source, limits, code, words) in cases {
        let error = import::inspect(&paths, &source, limits, &mut |_| {}).expect_err("refused");
        assert_eq!(error.code, code, "{}", source.display());
        assert!(error.message.contains(words), "{}", error.message);
    }
    assert!(!temp.0.join("escape.txt").exists());
    assert_eq!(entries_in(&paths.staging()), 0);
    // A person reads a size in the unit that suits it.
    for (bytes, shown) in [
        (1, "1 byte"),
        (300, "300 bytes"),
        (2150, "2.1 KB"),
        ((1 << 20) - 1, "1 MB"),
        (128 << 20, "128 MB"),
        (8 << 30, "8 GB"),
    ] {
        assert_eq!(text::size(bytes), shown);
    }
}

/// Review finding 5: a 7z archive of a few kilobytes that unpacks to 64 MiB
/// stops at the 1 MiB limit for one file, and leaves nothing in staging.
#[test]
fn a_7z_bomb_stops_at_the_limit() {
    use std::io::Read as _;
    let temp = Temp::new("bomb");
    let paths = Paths::at(temp.0.join("kjk"));
    let bomb = temp.0.join("bomb.7z");
    let mut writer =
        sevenz_rust2::ArchiveWriter::new(fs::File::create(&bomb).expect("makes the 7z"))
            .expect("starts the 7z");
    for name in ["override/a.tga", "override/b.tga"] {
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file(name),
                Some(std::io::repeat(0).take(32 << 20)),
            )
            .expect("writes an entry");
    }
    writer.finish().expect("finishes the 7z");
    assert!(fs::metadata(&bomb).expect("the 7z").len() < 1 << 20);
    let limits = Limits {
        file_bytes: 1 << 20,
        ..Limits::default()
    };
    let error = import::inspect(&paths, &bomb, limits, &mut |_| {}).expect_err("refused");
    assert_eq!(error.code, ErrorCode::ArchiveInvalid);
    assert_eq!(entries_in(&paths.staging()), 0);
}

/// Review finding 4: a folder mod with a link to a folder above it imports
/// without following the link, so it ends.
#[cfg(unix)]
#[test]
fn a_link_loop_in_a_folder_mod_ends() {
    let kjk = kjk("link-loop");
    let looped = kjk.download("looped");
    write_files(&looped, &[("override/appearance.2da", b"x")]);
    std::os::unix::fs::symlink(&looped, looped.join("override").join("again"))
        .expect("makes a link");
    let reply = kjk.run(vec![add(&looped)]);
    assert!(reply.changed);
    assert_eq!(kjk.library_len(), 1);
}

#[test]
fn text_commands_read_words_and_refuse_leftovers() {
    let cases: [(&str, &[&str]); 4] = [
        ("enable tslrcm", &["enable", "tslrcm"]),
        (
            "  add \"My Mods/a b.zip\"  --off",
            &["add", "My Mods/a b.zip", "--off"],
        ),
        (
            r#"profile new "Say \"hi\"" --game tsl"#,
            &["profile", "new", "Say \"hi\"", "--game", "tsl"],
        ),
        (r#"prefer a "x\\y.2da""#, &["prefer", "a", "x\\y.2da"]),
    ];
    for (line, want) in cases {
        assert_eq!(text::tokens(line).expect(line), want, "{line}");
    }
    assert!(text::tokens("add \"open").is_err());

    let lines = [
        (
            "move k1cp after k1r",
            ModCommand::Move {
                name: "k1cp".into(),
                to: Place::After("k1r".into()),
            },
        ),
        (
            "move a top",
            ModCommand::Move {
                name: "a".into(),
                to: Place::Top,
            },
        ),
        (
            "foundation override off",
            ModCommand::Foundation {
                part: mod_manager::Part::Override,
                on: false,
            },
        ),
        ("restore 4", ModCommand::Restore { rev: 4 }),
        ("keep k1r after k1cp", keep("k1cp", "k1r")),
        ("keep k1cp before k1r", keep("k1cp", "k1r")),
        (
            "add --off x.zip --option Full --at end",
            ModCommand::Add {
                path: "x.zip".into(),
                option: Some("Full".into()),
                off: true,
                at: mod_manager::At::End,
            },
        ),
        (
            "profile new \"Big mods\" --game tsl",
            ModCommand::ProfileNew {
                name: "Big mods".into(),
                game: "tsl".into(),
                from: None,
            },
        ),
    ];
    for (line, want) in lines {
        let command = text::parse(line).expect(line);
        assert!(
            mod_manager::bus::describe(&command).ends_with('.'),
            "{line}"
        );
        assert_eq!(command, want, "{line}");
    }
    for bad in [
        "",
        "move a",
        "fly away",
        "restore x",
        "foundation ja maybe",
        "enable K1 Community Patch",
        "move a top now",
        "undo 3",
        "enable --bogus a",
        "enable a --off",
        "add",
        "keep a",
        "keep a top",
        "keep a after",
        "keep a after b c",
    ] {
        assert!(text::parse(bad).is_err(), "{bad}");
    }
    // A quoted name reads back as one word.
    for word in [
        "K1 Community Patch",
        "plain",
        "say \"hi\"",
        "back\\slash",
        "",
    ] {
        let line = format!("enable {}", text::quote(word));
        assert_eq!(
            text::parse(&line).expect(&line),
            ModCommand::Enable { name: word.into() },
            "{line}"
        );
    }
}

#[test]
fn slugs_are_safe_file_names() {
    for (title, expected) in [
        ("Restored & Fixed", "restored-fixed"),
        ("  TSLRCM 1.8.6  ", "tslrcm-1.8.6"),
        ("con", "con_"),
        ("NUL.txt", "nul_.txt"),
        ("../../etc", "etc"),
        ("???", "profile"),
        ("Ünïcode Mod", "n-code-mod"),
    ] {
        assert_eq!(slug::slug(title, "profile"), expected, "{title:?}");
        assert!(slug::is_slug(expected));
    }
    assert_eq!(slug::slug(&"a".repeat(100), "x").len(), slug::MAX_LEN);
    assert!(!slug::is_slug("Has Space"));
    // A reserved name keeps its mark when it is cut to the longest slug.
    let reserved = slug::slug(&format!("con.{}", "a".repeat(80)), "x");
    assert!(reserved.len() <= slug::MAX_LEN && reserved.starts_with("con_."));
    let long = slug::with_suffix(&"a".repeat(80), "12");
    assert!(long.len() <= slug::MAX_LEN && long.ends_with("-12"));
    // A slug with a dot is a slug, and a file name is not.
    for (word, named) in [
        ("tslrcm-1.8.6", Some("tslrcm-1.8.6")),
        ("default-tsl", Some("default-tsl")),
        ("default-tsl.toml", None),
        ("some/where", None),
        ("Has Space", None),
    ] {
        assert_eq!(slug::named_by(Path::new(word)).as_deref(), named, "{word}");
    }
}

#[test]
fn files_are_written_whole_and_locked() {
    let temp = Temp::new("fsio");
    let path = temp.0.join("a.json");
    for value in [1, 2] {
        fsio::write_json(&path, &value).expect("writes");
        assert_eq!(fsio::read_json::<i32>(&path).expect("reads"), Some(value));
    }
    assert_eq!(entries_in(&temp.0), 1);
    let lock = temp.0.join(".lock");
    let held = fsio::Lock::acquire(&lock).expect("locks");
    let waited = fsio::Lock::acquire_within(&lock, std::time::Duration::from_millis(30));
    assert!(waited.expect("tries the lock").is_none());
    drop(held);
    assert!(
        fsio::Lock::acquire_within(&lock, std::time::Duration::from_millis(30))
            .expect("tries the lock")
            .is_some()
    );
}

/// A writer that fails, as standard output does once its reader is gone.
struct Gone;

impl std::io::Write for Gone {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Review finding 15: serve answers errors in the error envelope, a batch
/// refuses a request about another profile, and watch stops when its reader
/// is gone.
#[test]
fn serve_and_watch_answer_and_stop() {
    let refused = serve::reply(
        &json!(7),
        Err(mod_manager::Error::new(ErrorCode::RevConflict, "changed").at_rev(Some(3))),
    );
    assert_eq!(refused["ok"], json!(false));
    assert_eq!(refused["id"], json!(7));
    assert_eq!(refused["error_code"], json!("REV_CONFLICT"));
    assert_eq!(refused["current_rev"], json!(3));
    let answered = serve::reply(&json!("a"), Ok(json!({ "rev": 1 })));
    assert_eq!(answered["result"]["rev"], json!(1));

    let kjk = kjk("serve");
    let lines = [
        json!({ "op": "begin", "id": 1, "profile": "default-tsl" }),
        json!({ "op": "run", "id": 2, "line": "lock", "profile": "other" }),
        json!({ "op": "end", "id": 3 }),
    ];
    let input: String = lines.iter().map(|line| format!("{line}\n")).collect();
    let written = Arc::new(Mutex::new(Vec::<u8>::new()));
    let out: Out = written.clone();
    serve::serve(&kjk.service, None, "test", input.as_bytes(), out).expect("serves");
    let text = String::from_utf8(written.lock().expect("the output").clone()).expect("text");
    let replies: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["type"] == "reply")
        .collect();
    assert_eq!(replies[1]["ok"], false, "{text}");
    assert_eq!(replies[2]["ok"], false, "{text}");

    kjk.add("alpha");
    let gone: Out = Arc::new(Mutex::new(Gone));
    let (done, finished) = std::sync::mpsc::channel();
    let paths = kjk.paths().clone();
    std::thread::spawn(move || {
        serve::watch(&paths, &gone, 0, serve::Wakes::new());
        let _ = done.send(());
    });
    assert!(
        finished
            .recv_timeout(std::time::Duration::from_secs(10))
            .is_ok(),
        "watch stops when its reader is gone"
    );
}

/// The profile file's mod manager fields, its digest and its prefix mount
/// (plan section 5).
mod profile_file {
    use std::path::PathBuf;

    use vfs::Game;
    use vfs::profile::{
        InstallPurity, LayerKind, Manager, MountedLayer, Profile, ProfileLayer, ProfileMount,
    };

    const FULL: &str = r#"schema_version = 1
name = "Restored"
game = "tsl"
jedi_academy = false
combat_mode = "example.combat_mode"
workshop_items = ["485537937", "1234"]
workshop_off = ["1234"]

[[layers]]
name = "install"
kind = "install"
enabled = true

[[layers]]
name = "tslrcm"
kind = "mod_folder"
path = "mods/tslrcm"
enabled = true
hidden_files = ["Override/a.2da"]

[manager]
locked = true
pins = ["tslrcm"]

[[manager.groups]]
name = "Fixes"
mods = ["tslrcm"]

[[manager.order_rules]]
first = "tslrcm"
then = "m478"

[[manager.ignored]]
code = "M202"
mods = ["m478", "tslrcm"]

[manager.notes]
tslrcm = "Install first."
"#;

    fn full() -> Profile {
        Profile::from_toml(FULL).expect("parses")
    }

    /// An enabled layer `name` of `kind` in a folder of the same name.
    fn layer(name: &str, kind: LayerKind) -> ProfileLayer {
        ProfileLayer {
            name: name.into(),
            kind,
            path: Some(PathBuf::from(name)),
            namespace: None,
            enabled: true,
            hidden_files: Vec::new(),
        }
    }

    #[test]
    fn new_fields_round_trip() {
        let profile = full();
        assert_eq!(profile.foundation.jedi_academy, Some(false));
        assert_eq!(profile.layers[1].hidden_files, vec!["Override/a.2da"]);
        assert!(profile.manager.locked);
        assert_eq!(profile.manager.notes["tslrcm"], "Install first.");
        assert_eq!(
            Profile::from_toml(&profile.to_toml()).expect("reparses"),
            profile
        );
    }

    #[test]
    fn digest_covers_only_what_the_game_loads() {
        let base = full();
        let same: [fn(&mut Profile); 6] = [
            |p| p.name = "Renamed".into(),
            |p| p.manager = Manager::default(),
            |p| {
                p.manager.notes.insert("x".into(), "y".into());
            },
            |p| {
                let mut off = p.layers[1].clone();
                off.name = "off".into();
                off.enabled = false;
                p.layers.push(off);
            },
            |p| p.foundation.combat_mode = None,
            |p| p.foundation.jedi_academy = None,
        ];
        let differs: [fn(&mut Profile); 5] = [
            |p| p.layers[1].hidden_files.clear(),
            |p| p.foundation.workshop_items = None,
            |p| p.foundation.workshop_off = None,
            |p| p.layers[1].enabled = false,
            |p| {
                let mut early = layer("override", LayerKind::Override);
                early.path = None;
                early.enabled = false;
                p.layers.push(early);
            },
        ];
        for (edits, equal) in [(&same[..], true), (&differs[..], false)] {
            for (index, edit) in edits.iter().enumerate() {
                let mut changed = base.clone();
                edit(&mut changed);
                assert_eq!(changed.digest() == base.digest(), equal, "edit {index}");
            }
        }
    }

    #[test]
    fn stock_profile_is_stock_equivalent() {
        let stock = Profile::stock("Default", Game::Kotor2);
        assert!(stock.is_stock_equivalent());
        assert!(!full().is_stock_equivalent());
        let mut off = stock.clone();
        off.layers[1].enabled = false;
        assert!(!off.is_stock_equivalent());
    }

    #[test]
    fn prefix_mount_drops_later_mod_layers() {
        let mut profile = Profile::stock("p", Game::Kotor2);
        profile
            .layers
            .insert(1, layer("early", LayerKind::ModFolder));
        profile.layers.push(layer("patch", LayerKind::TslPatch));
        profile.layers.push(layer("late", LayerKind::ModFolder));
        let mount = |profile: &Profile| ProfileMount {
            active_layers: (profile.layers.iter().enumerate())
                .map(|(profile_index, layer)| MountedLayer {
                    name: layer.name.clone(),
                    kind: layer.kind,
                    path: PathBuf::from(&layer.name),
                    namespace: None,
                    materialized_path: None,
                    archive: None,
                    hidden_files: Vec::new(),
                    converted: Vec::new(),
                    profile_index,
                })
                .collect(),
            profile: profile.clone(),
            base_dir: None,
            materialized_overlays: Vec::new(),
            purity: InstallPurity::Unknown,
        };
        let patch_at = 4;
        let prefix = mount(&profile).prefix_mount(patch_at);
        let names: Vec<&str> = prefix
            .profile
            .layers
            .iter()
            .map(|l| l.name.as_str())
            .collect();
        assert_eq!(names, ["install", "early", "override", "workshop"]);
        let mut edited = profile.clone();
        edited.layers[5].namespace = Some("other".into());
        assert_eq!(
            mount(&edited).prefix_mount(patch_at).profile.digest(),
            prefix.profile.digest()
        );
    }
}

/// The game's own choice of a profile, with synthetic installs. These open
/// the game crate, which only the `rig` feature links.
#[cfg(feature = "rig")]
pub(crate) mod game_profiles {
    use std::path::PathBuf;
    use std::sync::Arc;

    use kjk_game::net_join::{HostSession, JoinWay, checked, next_way, way_for};
    use kjk_game::profile::LoadedProfile;
    use kjk_game::session_flow::RunContext;
    use mod_manager::issues::{self, DigestCache};
    use mod_manager::scan::Checks;
    use mod_manager::{Paths, query, text};
    use net::handshake::Refusal;
    use record::trust::{TofuStore, TrustRing};
    use vfs::Game;
    use vfs::profile::{LayerKind, Profile, ProfileLayer};

    use super::{Kjk, Temp, kjk, manifest, write_files};

    /// A profile of `game` that loads more than the game alone.
    fn loaded(game: Game) -> Arc<LoadedProfile> {
        let mut profile = Profile::stock("Modded", game);
        for layer in &mut profile.layers {
            if layer.kind == LayerKind::Workshop {
                layer.enabled = false;
            }
        }
        assert!(!profile.is_stock_equivalent());
        let loaded = LoadedProfile::from_profile_with_trust(
            profile,
            None,
            &TrustRing::default(),
            &TofuStore::default(),
        )
        .expect("loads the profile");
        Arc::new(loaded)
    }

    /// A run with an active profile for each of `games`.
    fn context(games: &[Game]) -> RunContext {
        RunContext {
            active: (games.iter())
                .map(|game| (PathBuf::from(game.key()), loaded(*game)))
                .collect(),
            ..RunContext::default()
        }
    }

    pub(crate) fn empty_chitin_key() -> Vec<u8> {
        let mut key = vec![0u8; 64];
        key[..8].copy_from_slice(b"KEY V1  ");
        key[16..20].copy_from_slice(&64u32.to_le_bytes());
        key[20..24].copy_from_slice(&64u32.to_le_bytes());
        key
    }

    /// A KOTOR install with the module `end_m01aa` and a KOTOR II install
    /// with the module `001ebo`.
    pub(crate) fn discovery(temp: &Temp) -> vfs::Discovery {
        let installs = [
            (Game::Kotor1, "swkotor.exe", "modules/end_m01aa.rim"),
            (Game::Kotor2, "swkotor2.exe", "modules/001ebo.rim"),
        ]
        .into_iter()
        .map(|(game, program, module)| {
            let dir = temp.0.join(game.key());
            write_files(
                &dir,
                &[
                    ("chitin.key", &empty_chitin_key()),
                    ("dialog.tlk", b"TLK V3.0"),
                    (module, b"RIM V1.0"),
                    (program, b"MZ"),
                ],
            );
            vfs::install_at(game, &dir).expect("a synthetic install")
        })
        .collect();
        vfs::Discovery {
            installs,
            refusals: Vec::new(),
        }
    }

    /// Review finding 1: a session plays the profile of its own game, when
    /// one game is modded and when both are.
    #[test]
    fn each_session_plays_the_profile_of_its_game() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("session-games");
        let discovery = discovery(&temp);
        let modded: [&[Game]; 3] = [
            &[Game::Kotor1],
            &[Game::Kotor2],
            &[Game::Kotor1, Game::Kotor2],
        ];
        for active in modded {
            let run = context(active);
            // A new game or a save of each game, and a warp to a module
            // of each game.
            for (game, module) in [(Game::Kotor1, "end_m01aa"), (Game::Kotor2, "001ebo")] {
                let want = active.contains(&game).then_some(game);
                let from_save = run.game_of_save(&discovery, Some(game.key()), "unknown");
                let from_module = run.game_of_module(&discovery, module);
                let from_old_save = run.game_of_save(&discovery, None, module);
                for found in [Some(game), from_save, from_module, from_old_save] {
                    assert_eq!(found, Some(game), "{active:?} {module}");
                    let picked = run.loaded_profile(found).map(|loaded| loaded.profile.game);
                    assert_eq!(picked, want, "{active:?} {module}");
                }
            }
            // A module that only a mod adds belongs to the one modded game.
            let added = run.game_of_module(&discovery, "801dro");
            assert_eq!(added, (active.len() == 1).then(|| active[0]), "{active:?}");
            assert_eq!(run.profiles().len(), active.len());
        }
    }

    /// The rules of a mod that changes one rule.
    pub(crate) fn modded_rules() -> Arc<rules::RuleBook> {
        let mut rules = rules::RuleBook::defaults();
        let doubled = rules.combat.damage.pace * 2;
        rules
            .apply_toml(&format!("[combat.damage]\npace = {doubled}\n"))
            .expect("changes a rule");
        Arc::new(rules)
    }

    /// Review finding 1: a join offers each profile in turn and plays the
    /// profile of the host's game.
    #[test]
    fn a_join_plays_the_profile_of_the_hosts_game() {
        let host = |game| HostSession {
            game: Some(game),
            ja_assets: true,
            allow_client_mods: true,
        };
        let plain = JoinWay::plain(Vec::new());
        let tsl = JoinWay {
            game: Some(Game::Kotor2),
            rules: modded_rules(),
            client_mods: vec!["look".into()],
            ..plain.clone()
        };
        let k1 = JoinWay {
            game: Some(Game::Kotor1),
            ..plain.clone()
        };
        let ways = [tsl.clone(), k1.clone(), plain.clone()];
        let editions = Refusal::RulesEdition {
            host: plain.rules.handshake_edition(),
            here: tsl.rules.handshake_edition(),
        };
        // A KOTOR host without mods refuses the KOTOR II profile's rules.
        assert_eq!(next_way(&ways, 0, &editions), Some(1));
        assert_eq!(
            next_way(&ways, 0, &Refusal::ClientMods { count: 1 }),
            Some(1)
        );
        assert_eq!(next_way(&ways, 2, &editions), None);
        // The KOTOR way was taken, and the host plays KOTOR.
        assert_eq!(way_for(&ways, &host(Game::Kotor1), 1), 1);
        // A KOTOR II host took the KOTOR II way.
        assert_eq!(way_for(&ways, &host(Game::Kotor2), 0), 0);
        // With only a KOTOR II profile, a KOTOR host plays no profile, and
        // the plain way is the same as the way the host took.
        let only_tsl = [tsl.clone(), plain.clone()];
        let accepted = next_way(&only_tsl, 0, &editions).expect("the plain way");
        let playing = way_for(&only_tsl, &host(Game::Kotor1), accepted);
        assert_eq!(playing, 1);
        assert!(checked(&only_tsl, playing, &host(Game::Kotor1), accepted));
        assert!(!checked(&only_tsl, 0, &host(Game::Kotor1), accepted));
    }

    /// Review finding 7: the game loads a profile with a broken `mod.toml`
    /// without that mod, and with every other mod.
    #[test]
    fn the_game_pauses_a_mod_with_a_broken_manifest() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("game-broken-manifest");
        write_files(
            &temp.0,
            &[
                ("good/mod.toml", manifest("good", &[]).as_bytes()),
                ("broken/mod.toml", b"not toml ["),
                ("packed.kjkmod/readme.txt", b"a folder, not a file"),
            ],
        );
        let mut profile = Profile::stock("Broken", Game::Kotor2);
        for (name, kind) in [
            ("good", LayerKind::ModFolder),
            ("broken", LayerKind::ModFolder),
            ("packed.kjkmod", LayerKind::KjkMod),
        ] {
            profile.layers.push(ProfileLayer {
                name: name.into(),
                kind,
                path: Some(PathBuf::from(name)),
                namespace: None,
                enabled: true,
                hidden_files: Vec::new(),
            });
        }
        let loaded = LoadedProfile::from_profile_with_trust(
            profile,
            Some(&temp.0),
            &TrustRing::default(),
            &TofuStore::default(),
        )
        .expect("loads without the broken mods");
        let paused: Vec<Option<&str>> = (loaded.paused.iter())
            .map(|pause| pause.layer.as_deref())
            .collect();
        assert_eq!(paused, [Some("packed.kjkmod"), Some("broken")]);
        let ids: Vec<&str> = (loaded.solved_mods.iter())
            .map(|solved| solved.manifest.id.as_str())
            .collect();
        assert_eq!(ids, ["good"]);
    }

    /// The shadow report of the active KOTOR II profile of `kjk` on the
    /// synthetic install of `discovery`. Patchers write their output in the
    /// test's folder.
    fn shadow_report(kjk: &Kjk, discovery: &vfs::Discovery) -> Vec<issues::Issue> {
        let file = kjk.paths().profile("default-tsl");
        let loaded = LoadedProfile::from_file(&file).expect("loads the profile");
        let patches = ::store::Store::at(kjk.temp.0.join("patches"));
        let install = kjk_game::installs::open_with_profile_in_store(
            discovery,
            Game::Kotor2,
            &loaded,
            None,
            &patches,
        )
        .expect("opens the install");
        let base = install.base().expect("the install's resolver");
        let mount = install.profile_mount().expect("the profile's mount");
        issues::shadow_report(base, mount, &mut DigestCache::default())
    }

    /// The full check of a kjk folder on the synthetic install.
    pub(crate) struct Report<'a>(pub &'a Kjk, pub &'a vfs::Discovery);

    impl Checks for Report<'_> {
        fn install_issues(
            &self,
            _: &Paths,
            _: &str,
            _: &Profile,
        ) -> mod_manager::Result<Vec<issues::Issue>> {
            Ok(shadow_report(self.0, self.1))
        }
    }

    /// The full check of a real install offers "Keep this order" as a
    /// command. After that command kjk no longer shows the warning, also
    /// after another full check. When the player takes the command back, the
    /// warning returns without a new check.
    #[test]
    fn a_kept_order_hides_the_warning_of_the_full_check() {
        approved_tests::init_stage_plugins();
        let kjk = kjk("keep-report");
        kjk.add("alpha");
        kjk.add("beta");
        let discovery = discovery(&kjk.temp);
        let target = kjk.request(Vec::new()).target;
        let full = Report(&kjk, &discovery);
        let shown = |checks: Option<&dyn Checks>| {
            query::issues(&kjk.service, &target, checks).expect("checks")
        };
        let found = shown(Some(&full));
        let [warning] = found.as_slice() else {
            panic!("one warning: {found:?}");
        };
        assert_eq!(warning.code, "M202");
        assert_eq!(warning.mods, ["alpha", "beta"]);
        let fix = (warning.fixes.iter())
            .find(|fix| fix.label == "Keep this order")
            .expect("the warning offers to keep the order");
        let commands = (fix.commands.iter())
            .map(|line| text::parse(line).expect(line))
            .collect();
        assert!(kjk.run(commands).changed);
        assert!(shown(None).is_empty());
        assert!(shown(Some(&full)).is_empty());
        let codes = |found: &[issues::Issue]| -> Vec<&str> {
            found.iter().map(|issue| issue.code).collect()
        };
        for (line, back) in [
            ("undo", true),
            ("redo", false),
            ("unignore M202 alpha beta", true),
        ] {
            let reply = kjk.run(vec![text::parse(line).expect(line)]);
            let expected: &[&str] = if back { &["M202"] } else { &[] };
            assert_eq!(codes(&reply.issues_added), expected, "{line}");
            assert_eq!(codes(&shown(None)), expected, "{line}");
        }
    }

    /// A 2DA with the one column `label` and a row for each of `labels`.
    pub(crate) fn two_da(labels: &[&str]) -> Vec<u8> {
        fmt_odyssey::twoda::TwoDa {
            columns: vec![b"label".to_vec()],
            row_labels: (0..labels.len())
                .map(|row| row.to_string().into_bytes())
                .collect(),
            cells: (labels.iter())
                .map(|label| vec![label.as_bytes().to_vec()])
                .collect(),
            column_separator: b'\t',
            row_separator: b'\t',
        }
        .write()
    }

    /// A patcher that edits a file of an earlier mod keeps that mod's
    /// changes, so the report raises no warning for it. A file that the
    /// patcher copies in whole does replace the earlier mod's copy, and the
    /// report warns about it. Spice of Life and TOMB edit appearance.2da of
    /// TSLRCM in this way.
    #[test]
    fn a_patcher_that_edits_a_file_merges_it() {
        approved_tests::init_stage_plugins();
        let kjk = kjk("patch-merge");
        let changes = "[InstallList]\ninstall_folder0=Override\n\
            [install_folder0]\nReplace0=portraits.2da\n\
            [2DAList]\nTable0=appearance.2da\n\
            [appearance.2da]\nAddRow0=gamma_row\n\
            [gamma_row]\nlabel=GAMMA\n";
        write_files(
            &kjk.download("lower"),
            &[
                ("override/appearance.2da", &two_da(&["LOWER"])),
                ("override/portraits.2da", &two_da(&["LOWER"])),
            ],
        );
        write_files(
            &kjk.download("gamma"),
            &[
                ("tslpatchdata/changes.ini", changes.as_bytes()),
                ("tslpatchdata/portraits.2da", &two_da(&["GAMMA"])),
            ],
        );
        kjk.add("lower");
        kjk.add("gamma");
        let discovery = discovery(&kjk.temp);
        let found = shadow_report(&kjk, &discovery);
        let shown: Vec<(&str, &[String], &[String])> = (found.iter())
            .map(|issue| (issue.code, issue.files.as_slice(), issue.mods.as_slice()))
            .collect();
        let mods = ["lower".to_string(), "gamma".to_string()];
        let files = ["portraits.2da".to_string()];
        assert_eq!(shown, [("M202", files.as_slice(), mods.as_slice())]);
    }

    /// A patcher at the end of the list edits a file that the mods before it
    /// already replaced, and the report still shows who replaced whom. A
    /// file that a patcher copies in whole counts as the mod's own file.
    #[test]
    fn a_later_patcher_hides_no_earlier_replacement() {
        approved_tests::init_stage_plugins();
        let kjk = kjk("patch-over");
        let changes = "[InstallList]\ninstall_folder0=Override\n\
            [install_folder0]\nReplace0=portraits.2da\n\
            [2DAList]\nTable0=appearance.2da\nTable1=racialtypes.2da\n\
            [appearance.2da]\nAddRow0=gamma_row\n\
            [racialtypes.2da]\nAddRow0=gamma_row\n\
            [gamma_row]\nlabel=GAMMA\n";
        type Files = Vec<(&'static str, Vec<u8>)>;
        let mods: [(&str, Files); 4] = [
            (
                "lower",
                vec![
                    ("override/appearance.2da", two_da(&["LOWER"])),
                    ("override/racialtypes.2da", two_da(&["LOWER"])),
                ],
            ),
            (
                "middle",
                vec![("override/appearance.2da", two_da(&["MIDDLE"]))],
            ),
            (
                "gamma",
                vec![
                    ("tslpatchdata/changes.ini", changes.as_bytes().to_vec()),
                    ("tslpatchdata/portraits.2da", two_da(&["GAMMA"])),
                ],
            ),
            (
                "upper",
                vec![
                    ("override/portraits.2da", two_da(&["UPPER"])),
                    ("override/racialtypes.2da", two_da(&["UPPER"])),
                ],
            ),
        ];
        for (name, files) in &mods {
            let files: Vec<(&str, &[u8])> = (files.iter())
                .map(|(rel, bytes)| (*rel, bytes.as_slice()))
                .collect();
            write_files(&kjk.download(name), &files);
            kjk.add(name);
        }
        let found = shadow_report(&kjk, &discovery(&kjk.temp));
        let shown: Vec<String> = (found.iter())
            .map(|issue| {
                format!(
                    "{} {} {}",
                    issue.code,
                    issue.mods.join(" "),
                    issue.files.join(" ")
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                "M202 gamma upper portraits.2da",
                "M202 lower middle appearance.2da",
                "M202 lower upper racialtypes.2da",
                "M207 gamma upper racialtypes.2da",
            ]
        );
    }
}
