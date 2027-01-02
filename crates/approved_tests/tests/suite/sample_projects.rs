//! The four sample projects (`samples/projects`): the rules of their sessions and the checks that
//! play them. The checks themselves are programs of their own, because they need the scripts of
//! mods and several processes.

use std::fs;
use std::path::{Path, PathBuf};

use record::{
    AbsentRule, ClockRule, DefeatRule, GuestPlays, ModManifest, ModSource, PauseRule,
    ReputationOwner, SessionSection,
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn manifest(folder: &str) -> ModManifest {
    let path = root().join("samples/projects").join(folder);
    let source = ModSource::open(&path).unwrap_or_else(|why| panic!("{folder}: {why}"));
    let read = source.manifest();
    read.unwrap_or_else(|why| panic!("{folder}: {why}"))
}

fn rules(folder: &str) -> SessionSection {
    let session = manifest(folder).campaign.session;
    session.unwrap_or_else(|| panic!("{folder} has no session rules"))
}

/// The same content is played alone, with friends and on a server. Only the rules differ.
#[test]
fn each_project_has_the_rules_of_its_kind_of_game() {
    let same_content = manifest("wayfarers");
    assert_eq!(same_content.campaign.session, None);
    for kind in ["alone", "together", "server"] {
        let needs = manifest(&format!("wayfarers/rules/{kind}")).requires_mods;
        assert_eq!(needs, [same_content.id.as_str()], "{kind}");
    }

    let alone = SessionSection {
        seats: Some(1),
        guests: GuestPlays::Nobody,
        save_every_min: Some(10),
        ..rules("frontier")
    };
    assert_eq!(rules("frontier"), alone);
    assert_eq!(rules("wayfarers/rules/alone"), alone);
    assert_eq!(alone.credits, ReputationOwner::Group);

    let company = rules("gatelanes");
    assert_eq!(
        (company.seats, company.guests),
        (Some(3), GuestPlays::Companion)
    );
    assert_eq!(company.items, ReputationOwner::Group);

    let together = rules("wayfarers/rules/together");
    assert_eq!((together.seats, together.pause), (Some(6), PauseRule::Host));
    assert_eq!(together.absent, AbsentRule::SleepsAboard);

    for server in ["wayfarers/rules/server", "settlers/mod"] {
        let rules = rules(server);
        assert!(rules.seats > Some(6), "{server}");
        assert_eq!(rules.clock, ClockRule::Fixed, "{server}");
        assert_eq!(rules.pause, PauseRule::Nobody, "{server}");
        assert_eq!(rules.defeat, DefeatRule::SafePlace, "{server}");
    }
    for own in [
        "wayfarers/rules/together",
        "wayfarers/rules/server",
        "settlers/mod",
    ] {
        let rules = rules(own);
        assert_eq!(rules.credits, ReputationOwner::Character, "{own}");
        assert_eq!(rules.items, ReputationOwner::Character, "{own}");
    }
    // Only the program of Settlers approves trades.
    assert_eq!(rules("settlers/mod").trade_approval_s, Some(10));
    assert_eq!(rules("wayfarers/rules/server").trade_approval_s, None);
}

/// CI plays all four projects.
#[test]
fn ci_plays_every_project() {
    let ci = root().join(".github/workflows/ci.yml");
    let ci = fs::read_to_string(ci).expect("the workflow of CI");
    let checks = root().join("crates/vehicle_probes/src/projects.rs");
    let checks = fs::read_to_string(checks).expect("the checks of the projects");
    for program in ["projects", "settle"] {
        assert!(
            ci.contains(&format!("target/ci-test/examples/{program}\n")),
            "{program}"
        );
    }
    let folders = fs::read_dir(root().join("samples/projects")).expect("the projects");
    for folder in folders.map(|folder| folder.expect("a folder")) {
        let name = folder.file_name().into_string().expect("a name");
        if folder.path().is_dir() && name != "settlers" {
            assert!(
                checks.contains(&format!("Project::of(&[\"{name}\"")),
                "{name}"
            );
        }
        if folder.path().is_dir() {
            assert!(folder.path().join("README.md").is_file(), "{name}");
        }
    }
}
