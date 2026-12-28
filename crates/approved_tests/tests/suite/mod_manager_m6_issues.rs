//! The issues of a profile after the review of milestone M6: the first fix of
//! an issue always works, and one broken file hides no issue of another mod.

use std::fs;
#[cfg(feature = "rig")]
use std::path::PathBuf;

use mod_manager::issues::Issue;
use mod_manager::{Computer, Games, ModCommand, query, text};
use vfs::profile::{JediAcademy, LayerKind, ProfileLayer};

use crate::mod_manager_m1::{Kjk, kjk, write_files};
use crate::mod_manager_m4::{NEEDS_JA, mod_toml, replaces_combat};

/// One mod of a profile.
#[derive(Clone, Copy, Default)]
struct Mod<'a> {
    /// The ID, or the ID after `k1:` for a mod of KOTOR.
    id: &'a str,
    /// The name in the profile, when it is not the ID.
    name: &'a str,
    /// The sections of its `mod.toml` after `[mod]`.
    rest: &'a str,
    /// The text of its record file.
    records: &'a str,
    off: bool,
}

fn a<'a>(id: &'a str, rest: &'a str) -> Mod<'a> {
    Mod {
        id,
        rest,
        ..Mod::default()
    }
}

/// A KOTOR II profile with the mods `mods`, as if somebody wrote the profile
/// by hand. Jedi Academy is on the computer, and the profile turned it off.
fn with(name: &str, mods: &[Mod]) -> Kjk {
    let mut kjk = kjk(name);
    kjk.service.paths.games = Games::Fixed(Computer {
        installs: Vec::new(),
        jedi_academy: JediAcademy::On,
    });
    let mut profile = kjk.profile();
    profile.foundation.jedi_academy = Some(false);
    for (nth, each) in mods.iter().enumerate() {
        let folder = kjk.download(&format!("mod-{nth}"));
        let manifest = mod_toml(each.id, each.rest);
        write_files(&folder, &[("mod.toml", manifest.as_bytes())]);
        if !each.records.is_empty() {
            let records = each.records.as_bytes();
            write_files(&folder, &[("records/one.rec.toml", records)]);
        }
        let own_name = [each.name, each.id]
            .into_iter()
            .find(|name| !name.is_empty());
        profile.layers.push(ProfileLayer {
            name: own_name.expect("a name").replace("k1:", ""),
            kind: LayerKind::ModFolder,
            path: Some(folder),
            namespace: None,
            enabled: !each.off,
            hidden_files: Vec::new(),
        });
    }
    let file = kjk.paths().profile("default-tsl");
    fs::write(file, profile.to_toml()).expect("writes the profile");
    kjk
}

fn issues(kjk: &Kjk) -> Vec<Issue> {
    let target = kjk.request(Vec::new()).target;
    query::issues(&kjk.service, &target, None).expect("the issues")
}

/// The commands of the first fix of `issue`. A fix that waits for a choice
/// takes the field `choice` of the first mod.
fn first_fix(issue: &Issue, choice: &str) -> Vec<ModCommand> {
    let fix = &issue.fixes[0];
    let more = match fix.choose {
        true => format!(" --take {choice}={}", text::quote(&issue.mods[0])),
        false => String::new(),
    };
    (fix.commands.iter())
        .map(|line| text::parse(&format!("{line}{more}")).expect(line))
        .collect()
}

const POWER: &str = "record = \"tsl:2da/spells/shared\"\n[fields]\ncost = ";

/// The first fix of an issue works at the moment when kjk shows the issue. The
/// issue is gone after it, whatever the mods of the profile say about each
/// other.
#[test]
fn the_first_fix_of_an_issue_removes_it() {
    let needs_base = "[requires]\nmods = [\"base\"]";
    let needs_two = "[requires]\nmods = [\"two\"]";
    let needs_one = "[requires]\nmods = [\"one\"]";
    let gives = "[[provides]]\ninterface = \"a.b@1\"";
    let stage = replaces_combat(false);
    let costs = ["1", "2"].map(|cost| format!("{POWER}{cost}\n"));
    let records = "[capabilities]\nrecords = true";
    let one = Mod {
        records: &costs[0],
        ..a("one", records)
    };
    let two = Mod {
        records: &costs[1],
        ..a("two", records)
    };
    let two_needs_one = format!("{needs_one}\n{records}");
    let rows = ["Id = 1", "Id = 2"].map(|id| {
        format!(
            "record = \"tsl:override/uti/blade\"\n[fields]\nProps = {{ remove = [{{ {id} }}] }}\n"
        )
    });
    let base_off = Mod {
        off: true,
        ..a("base", "")
    };
    // The mods, the code, and the first fix. An empty fix means that the
    // issue has none, because the player has to change something else.
    let cases: [(Vec<Mod>, &str, &str); 20] = [
        (vec![a("k1:one", "")], "M101", "Turn off one"),
        (vec![a("one", needs_base)], "M102", "Turn off one"),
        (vec![base_off, a("one", needs_base)], "M102", "Turn on base"),
        // The name in the profile is not always the ID of the mod.
        (
            vec![
                Mod {
                    name: "The Base",
                    ..base_off
                },
                a("one", needs_base),
            ],
            "M102",
            "Turn on The Base",
        ),
        (
            vec![
                Mod {
                    name: "base",
                    off: true,
                    ..a("another", "")
                },
                a("one", needs_base),
            ],
            "M102",
            "Turn off one",
        ),
        // The mod that is off cannot load either.
        (
            vec![
                Mod {
                    off: true,
                    ..a("base", "[requires]\nmods = [\"more\"]")
                },
                a("one", needs_base),
            ],
            "M102",
            "Turn off one",
        ),
        (vec![a("one", NEEDS_JA)], "M103", "Turn on Jedi Academy"),
        (
            vec![a("one", "[requires]\ninterfaces = [\"a.b@1\"]")],
            "M103",
            "Turn off one",
        ),
        (
            vec![a("one", ""), a("two", "[requires]\nconflicts = [\"one\"]")],
            "M104",
            "Turn off two",
        ),
        // Two and three mods with the same ID.
        (
            vec![
                a("one", ""),
                Mod {
                    name: "copy",
                    ..a("one", "")
                },
            ],
            "M104",
            "Turn off copy",
        ),
        (
            vec![
                a("one", ""),
                Mod {
                    name: "copy",
                    ..a("one", "")
                },
                Mod {
                    name: "more",
                    ..a("one", "")
                },
            ],
            "M104",
            "Turn off more",
        ),
        (
            vec![
                a("one", "[order]\nafter = [\"two\"]"),
                a("two", "[order]\nafter = [\"one\"]"),
            ],
            "M105",
            "",
        ),
        (
            vec![a("one", needs_two), a("two", needs_one)],
            "M105",
            "Turn off two",
        ),
        (
            vec![a("one", gives), a("two", gives)],
            "M106",
            "Turn off two",
        ),
        (
            vec![a("one", &stage), a("two", &stage)],
            "M108",
            "Turn off two",
        ),
        (
            vec![Mod {
                records: "[[broken\n",
                ..a("one", "")
            }],
            "M109",
            "Turn off one",
        ),
        (vec![one, two], "M201", "Use one's value"),
        // The second mod needs the first one, so their order cannot change.
        (
            vec![
                one,
                Mod {
                    rest: &two_needs_one,
                    ..two
                },
            ],
            "M201",
            "Choose the value of each field",
        ),
        (
            vec![
                Mod {
                    records: &rows[0],
                    ..one
                },
                Mod {
                    rest: &two_needs_one,
                    records: &rows[1],
                    ..two
                },
            ],
            "M201",
            "",
        ),
        // The game loads the first of two mods with the same ID. Below `two`
        // the first mod would no longer be that one.
        (
            vec![
                one,
                Mod {
                    name: "copy",
                    ..a("one", "")
                },
                two,
            ],
            "M201",
            "Choose the value of each field",
        ),
    ];
    for (nth, (mods, code, label)) in cases.into_iter().enumerate() {
        let what = format!("case {nth}, {code}");
        let kjk = with(&format!("m6-first-fix-{nth}"), &mods);
        let found = issues(&kjk);
        let issue = (found.iter()).find(|issue| issue.code == code);
        let issue = issue.unwrap_or_else(|| panic!("{what}: {found:?}"));
        let shown = issue.fixes.first().map_or("", |fix| fix.label.as_str());
        assert_eq!(shown, label, "{what}: {issue:?}");
        if label.is_empty() {
            continue;
        }
        kjk.run(first_fix(issue, "cost"));
        let left: Vec<String> = issues(&kjk).iter().map(Issue::key).collect();
        assert!(!left.contains(&issue.key()), "{what}: {left:?}");
    }
}

/// kjk names each record file that it cannot read, and it still warns about
/// the other mods. The game does not pause the mod, so kjk does not say that
/// it does.
#[test]
fn a_broken_record_file_hides_no_other_issue() {
    let records = "[capabilities]\nrecords = true";
    let costs = ["1", "2"].map(|cost| format!("{POWER}{cost}\n"));
    let mods = [
        Mod {
            records: &costs[0],
            ..a("one", records)
        },
        Mod {
            records: "= bad toml",
            ..a("broken", records)
        },
        Mod {
            records: &costs[1],
            ..a("two", records)
        },
    ];
    let kjk = with("m6-broken-records", &mods);
    write_files(
        &kjk.download("mod-1"),
        &[("records/two.rec.toml", b"\xff\xfe")],
    );
    let found = issues(&kjk);
    let titles: Vec<&str> = (found.iter())
        .filter(|issue| issue.code != "M206")
        .map(|issue| issue.title.as_str())
        .collect();
    assert_eq!(
        titles,
        [
            "kjk cannot read 2 record files of broken.",
            "two changes 1 value that one also changes.",
        ]
    );
    let broken = &found[0];
    assert_eq!((broken.code, &broken.paused), ("M109", &None));
    let error = broken.error.as_deref().expect("an error");
    for file in ["records/one.rec.toml", "records/two.rec.toml"] {
        assert!(broken.files.iter().any(|each| each.ends_with(file)));
        assert!(error.contains(file), "{file} in {error}");
    }
    // A patch of the healthy mods works, and a patch with the broken one says
    // what is wrong.
    let patch = |line: &str| {
        let command = text::parse(line).expect("a command");
        kjk.apply(kjk.request(vec![command]))
    };
    patch("patch one two --take cost=one").expect("a patch");
    write_files(
        &kjk.download("mod-0"),
        &[("records/one.rec.toml", costs[1].as_bytes())],
    );
    assert!(issues(&kjk).iter().any(|issue| issue.code == "M210"));
    let error = patch("patch one broken --take cost=one").expect_err("is refused");
    assert!(
        error.message.contains("cannot read every record file"),
        "{error:?}"
    );
}

/// The issues that only the full check finds.
#[cfg(feature = "rig")]
mod with_a_game {
    use mod_manager::Paths;
    use mod_manager::issues;
    use mod_manager::scan::Checks;
    use vfs::profile::Profile;

    use super::*;
    use crate::mod_manager_m1::game_profiles::{Report, discovery, two_da};

    /// The full check, with the mod `gamma` whose installer fails.
    struct Failing;

    impl Checks for Failing {
        fn install_issues(
            &self,
            _: &Paths,
            _: &str,
            _: &Profile,
        ) -> mod_manager::Result<Vec<Issue>> {
            Ok(issues::patch_failures([("gamma", false, "an error")]))
        }
    }

    type Files<'a> = &'a [(&'a str, &'a [u8])];
    type Folders<'a> = &'a [(&'a str, Files<'a>)];

    #[test]
    fn the_first_fix_of_a_replaced_file_works() {
        approved_tests::init_stage_plugins();
        let (alpha, beta, gamma) = (two_da(&["A"]), two_da(&["B"]), two_da(&["C"]));
        let changes = "[InstallList]\ninstall_folder0=Override\n\
            [2DAList]\nTable0=appearance.2da\n\
            [appearance.2da]\nAddRow0=gamma_row\n\
            [gamma_row]\nlabel=GAMMA\n";
        let file = "override/appearance.2da";
        let packed = "packed.kjkmod";
        // The mods in order, the issue of the first and the last one, and its
        // first fix.
        let cases: [(Folders, &str, &str); 5] = [
            (
                &[("alpha", &[(file, &alpha)]), ("beta", &[(file, &beta)])],
                "M202",
                "Use alpha's file",
            ),
            // kjk cannot hide the file of a .kjkmod between the two mods.
            (
                &[
                    ("alpha", &[(file, &alpha)]),
                    (packed, &[(file, &gamma)]),
                    ("beta", &[(file, &beta)]),
                ],
                "M202",
                "Keep this order",
            ),
            (
                &[
                    ("alpha", &[("override/k_ai.ncs", b"a")]),
                    ("beta", &[("override/k_ai.ncs", b"b")]),
                ],
                "M208",
                "Use alpha's file",
            ),
            (
                &[
                    ("lower", &[(file, &alpha)]),
                    ("gamma", &[("tslpatchdata/changes.ini", changes.as_bytes())]),
                    ("beta", &[(file, &beta)]),
                ],
                "M207",
                "Load beta first",
            ),
            (
                &[("gamma", &[("tslpatchdata/changes.ini", changes.as_bytes())])],
                "M107",
                "Turn off gamma",
            ),
        ];
        for (nth, (mods, code, label)) in cases.into_iter().enumerate() {
            let what = format!("case {nth}, {code}");
            let kjk = kjk(&format!("m6-first-file-fix-{nth}"));
            for (name, files) in mods {
                let path = kjk.download(name);
                if *name == packed {
                    pack(&path, files);
                } else {
                    write_files(&path, files);
                }
                kjk.run(vec![crate::mod_manager_m1::add(path)]);
            }
            let discovery = discovery(&kjk.temp);
            let report = Report(&kjk, &discovery);
            let checks: &dyn Checks = if code == "M107" { &Failing } else { &report };
            let target = kjk.request(Vec::new()).target;
            let full = query::issues(&kjk.service, &target, Some(checks)).expect("checks");
            let last = mods[mods.len() - 1].0;
            let issue = (full.iter())
                .find(|issue| issue.code == code && issue.mods.iter().any(|name| name == last))
                .unwrap_or_else(|| panic!("{what}: {full:?}"));
            assert_eq!(issue.fixes[0].label, label, "{what}");
            kjk.run(first_fix(issue, ""));
            let full = match code {
                "M107" => issues(&kjk),
                _ => query::issues(&kjk.service, &target, Some(checks)).expect("checks"),
            };
            let left: Vec<String> = full.iter().map(Issue::key).collect();
            assert!(!left.contains(&issue.key()), "{what}: {left:?}");
        }
    }

    /// Writes the mod `packed` with the files `files` as a `.kjkmod`.
    fn pack(path: &PathBuf, files: Files) {
        let mut entries = vec![("mod.toml".to_string(), mod_toml("packed", "").into_bytes())];
        entries.extend((files.iter()).map(|(file, bytes)| (file.to_string(), bytes.to_vec())));
        let bytes = vfs::kjkm::KjkmArchive::pack_entries(&entries, vfs::kjkm::Compression::Store);
        fs::write(path, bytes.expect("packs")).expect("writes the .kjkmod");
    }
}
