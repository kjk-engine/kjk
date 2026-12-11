//! Tests for M5 kjk Studio packaging and release workflow invariants
//! (findings 64 and 86, decisions D9 and D10).

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let dir = std::env::temp_dir().join(format!(
        "kjk-studio-release-{tag}-{}-{nanos}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn studio_package_naming_and_nexus_isolation() {
    let cases = [
        ("v0.21.0", "macos", "aarch64"),
        ("v0.21.0", "windows", "x86_64"),
        ("v0.21.0", "linux", "x86_64"),
        ("v0.21.0-rc.1", "macos", "aarch64"),
        ("v0.20.0-12-g1033783e0", "linux", "x86_64"),
    ];
    for (version, os, arch) in cases {
        let studio = xtask::dist::package_name(true, version, os, arch);
        assert_eq!(studio, format!("kjk-studio-{os}-{arch}-{version}"));
        assert!(
            !studio.starts_with("kjk-v"),
            "Studio package {studio} must never start with kjk-v"
        );
        assert!(
            !studio.ends_with(&format!("-{os}-{arch}")),
            "Studio package {studio} must keep the version last so launcher <= 0.6.0 skips it"
        );

        let player = xtask::dist::package_name(false, version, os, arch);
        assert_eq!(player, format!("kjk-{version}-{os}-{arch}"));
        assert!(player.starts_with("kjk-v"));
        assert!(player.ends_with(&format!("-{os}-{arch}")));
    }
}

#[test]
fn studio_package_extras_readme_and_icon_mit_notice() {
    let root = xtask::repo_root();
    let stage = temp_dir("extras");
    xtask::dist::stage_studio_extras(&root, &stage).expect("stage studio extras");

    let required_files = [
        "README.txt",
        "LICENSE.txt",
        "NOTICE.txt",
        "data/lights/bake.toml",
        "data/lights/fittings.toml",
        "data/lights/k1.toml",
        "data/lights/tsl.toml",
        "docs/modding-sdk/README.md",
        "docs/modding-sdk/tier1-spec.md",
        "docs/modding-sdk/tier3-spec.md",
        "docs/modding-sdk/studio/GUIDE.md",
        "docs/modding-sdk/studio/AGENT.md",
        "docs/modding-sdk/studio/DEMO.md",
        "docs/modding-sdk/studio/IMPORT.md",
        "skills/kjk-studio/SKILL.md",
        "skills/kjk-mod-tier1/SKILL.md",
        "skills/kjk-mod-tier3/SKILL.md",
    ];
    for rel in required_files {
        let path = stage.join(rel);
        assert!(path.is_file(), "missing staged Studio file {rel}");
    }

    let readme = std::fs::read_to_string(stage.join("README.txt")).expect("read README.txt");
    for expected in [
        "kjk Studio",
        "kjk Studio.app",
        "mod.toml",
        "engine_api = \"0.4\"",
        "does not export",
        "kjk-studio import",
        "override/kjk-*",
        "docs/modding-sdk/studio/IMPORT.md",
        "THIRD-PARTY-LICENSES-studio.html",
    ] {
        assert!(
            readme.contains(expected),
            "Studio README.txt missing expected phrase: {expected}"
        );
    }

    let notice = std::fs::read_to_string(stage.join("NOTICE.txt")).expect("read NOTICE.txt");
    for expected in [
        "Vjacheslav Trushkin",
        "https://github.com/cyberalien/line-md",
        "Permission is hereby granted, free of charge",
        "THE SOFTWARE IS PROVIDED \"AS IS\"",
    ] {
        assert!(
            notice.contains(expected),
            "Studio NOTICE.txt missing line-md MIT notice text (finding 64): {expected}"
        );
    }

    let root_license = std::fs::read_to_string(root.join("LICENSE")).expect("read LICENSE");
    let staged_license =
        std::fs::read_to_string(stage.join("LICENSE.txt")).expect("read LICENSE.txt");
    assert_eq!(root_license, staged_license);

    let _ = std::fs::remove_dir_all(&stage);
}

#[test]
fn release_and_nexus_workflows_enforce_studio_packaging_invariants() {
    let root = xtask::repo_root();
    let release_yml =
        std::fs::read_to_string(root.join(".github/workflows/release.yml")).expect("release.yml");
    for expected in [
        "studio:",
        "cargo xtask dist --studio",
        "shared-key: dist-fat-v3",
        "key: studio",
        "rm -rf target/packages",
        "kjk Studio.app:kjk-studio",
        "Vjacheslav Trushkin",
        "Permission is hereby granted, free of charge",
        "needs: [package, studio, sim]",
        "packages/kjk-studio-",
    ] {
        assert!(
            release_yml.contains(expected),
            "release.yml missing expected Studio configuration: {expected}"
        );
    }
    for forbidden in ["KJK-SDK", "kjk-sdk", "--sdk"] {
        assert!(
            !release_yml.contains(forbidden),
            "release.yml still contains stale SDK reference: {forbidden}"
        );
    }

    let nexus_yml = std::fs::read_to_string(root.join(".github/workflows/nexus-release.yml"))
        .expect("nexus-release.yml");
    assert!(
        nexus_yml.contains("--pattern 'kjk-v*.tar.gz' --pattern 'kjk-v*.zip'"),
        "nexus-release.yml must restrict downloads to kjk-v* archives"
    );
    assert!(
        !nexus_yml.contains("--pattern 'kjk-*.tar.gz'"),
        "nexus-release.yml must not match kjk-studio-* archives"
    );

    let nexus_sh =
        std::fs::read_to_string(root.join(".github/nexus-upload.sh")).expect("nexus-upload.sh");
    assert!(
        nexus_sh.contains("!= kjk-v\"$version\"-*"),
        "nexus-upload.sh must skip non-player archives"
    );
}
