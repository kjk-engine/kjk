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
    approved_tests::init_stage_plugins();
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
    approved_tests::init_stage_plugins();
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
        "docs/skills/kjk-mod-tier1.md",
        "docs/skills/kjk-mod-tier2.md",
        "docs/skills/kjk-mod-tier3-sim.md",
        "docs/skills/kjk-mod-tier3-view.md",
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
        "The Geist Project Authors",
        "indestructible type*",
        "SIL OPEN FONT LICENSE",
    ] {
        assert!(
            notice.contains(expected),
            "Studio NOTICE.txt missing the notice of an icon or a font (finding 64): {expected}"
        );
    }

    let root_license = std::fs::read_to_string(root.join("LICENSE")).expect("read LICENSE");
    let staged_license =
        std::fs::read_to_string(stage.join("LICENSE.txt")).expect("read LICENSE.txt");
    assert_eq!(root_license, staged_license);

    let _ = std::fs::remove_dir_all(&stage);
}

#[test]
fn studio_notice_appends_line_md_with_existing_mit_and_crlf() {
    approved_tests::init_stage_plugins();
    let root = temp_dir("notice-crlf");
    std::fs::write(
        root.join("NOTICE"),
        "Unrelated MIT Asset\n\nPermission is hereby granted, free of charge, to any person...\n",
    )
    .expect("write synthetic NOTICE");
    let icons_dir = root.join("crates/kjk_studio/icons");
    std::fs::create_dir_all(&icons_dir).expect("create icons dir");
    std::fs::write(
        icons_dir.join("LICENSE.md"),
        "Icons header\r\n---\r\nCopyright 2020 Vjacheslav Trushkin\r\n\r\nPermission is hereby granted, free of charge, to any person obtaining a copy.\r\n",
    )
    .expect("write synthetic CRLF LICENSE.md");
    let fonts = root.join("crates/kjk_studio/fonts");
    std::fs::create_dir_all(&fonts).expect("create fonts dir");
    for name in ["OFL-Geist.txt", "OFL-Jost.txt"] {
        std::fs::write(fonts.join(name), "SIL OPEN FONT LICENSE\r\nVersion 1.1\r\n")
            .expect("write synthetic font licence");
    }

    let notice = xtask::dist::studio_notice(&root).expect("build studio notice");
    assert!(
        notice.contains("Unrelated MIT Asset"),
        "existing NOTICE content must be preserved"
    );
    assert!(
        notice.contains("Vjacheslav Trushkin"),
        "line-md copyright must still be appended when NOTICE already has another MIT block"
    );
    assert!(
        notice.contains("line-md by Vjacheslav Trushkin"),
        "line-md section header must be appended"
    );

    let _ = std::fs::remove_dir_all(&root);
}

fn job_section<'a>(yml: &'a str, job: &str, next_job: Option<&str>) -> &'a str {
    let start_marker = format!("\n  {job}:\n");
    let start = yml
        .find(&start_marker)
        .unwrap_or_else(|| panic!("release.yml missing job `{job}:`"));
    let tail = &yml[start..];
    match next_job {
        Some(next) => {
            let end_marker = format!("\n  {next}:\n");
            let end = tail
                .find(&end_marker)
                .unwrap_or_else(|| panic!("release.yml missing job `{next}:` after `{job}:`"));
            &tail[..end]
        }
        None => tail,
    }
}

fn assert_clears_packages_after_upload(job_name: &str, section: &str) {
    let upload_idx = section
        .find("actions/upload-artifact@v4")
        .unwrap_or_else(|| panic!("{job_name} missing actions/upload-artifact@v4"));
    let after_upload = &section[upload_idx..];
    assert!(
        after_upload.contains("rm -rf target/packages"),
        "{job_name} must run `rm -rf target/packages` after actions/upload-artifact@v4"
    );
}

/// The shell lines of the step `name` in the job `section`.
#[cfg(unix)]
fn step_lines(section: &str, name: &str) -> String {
    let start = format!("- name: {name}\n");
    let step = section
        .split_once(&start)
        .unwrap_or_else(|| panic!("release.yml has no step {name}"))
        .1;
    let step = step.split("\n      - ").next().unwrap_or(step);
    let run = step.split_once("run: ").expect("the step runs something").1;
    run.strip_prefix("|\n").unwrap_or(run).to_string()
}

/// The draft has each Studio package with the name that the kjk Launcher looks
/// for, and `SHA256SUMS` lists it. The launcher refuses a package that is not
/// listed there. This runs the steps of the workflow on empty packages.
#[cfg(unix)]
#[test]
fn the_draft_lists_the_studio_packages_with_their_checksums() {
    use std::process::Command;
    let release_yml =
        std::fs::read_to_string(xtask::repo_root().join(".github/workflows/release.yml"))
            .expect("release.yml");
    let release_job = job_section(&release_yml, "release", None);
    let temp = std::env::temp_dir().join(format!("kjk-draft-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    let systems = [
        ("macos-arm64", "macos-aarch64", "tar.gz"),
        ("windows-x86_64", "windows-x86_64", "zip"),
        ("linux-x86_64", "linux-x86_64", "tar.gz"),
    ];
    let mut wanted = Vec::new();
    for (artifact, system, ending) in systems {
        for (folder, file) in [
            (format!("sim-{artifact}"), None),
            (
                artifact.to_string(),
                Some(format!("kjk-v0.27.0-{system}.{ending}")),
            ),
            (
                format!("studio-{artifact}"),
                Some(format!("kjk-studio-{system}-v0.27.0.{ending}")),
            ),
        ] {
            let folder = temp.join("artifacts").join(folder);
            std::fs::create_dir_all(&folder).expect("makes a folder");
            if let Some(file) = file {
                std::fs::write(folder.join(&file), &file).expect("writes a package");
                wanted.push(file);
            }
        }
    }
    // macOS can have the same program with another name.
    let sums = "command -v sha256sum >/dev/null || sha256sum() { shasum -a 256 \"$@\"; }";
    let script = format!(
        "set -e\n{sums}\n{}\ncd packages\n{}\n",
        step_lines(release_job, "packages whose sim test passed"),
        step_lines(release_job, "checksums"),
    );
    let ran = Command::new("bash")
        .args(["-c", &script])
        .current_dir(&temp)
        .output()
        .expect("runs bash");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(ran.status.success(), "{said}");
    let sums = std::fs::read_to_string(temp.join("packages/SHA256SUMS")).expect("SHA256SUMS");
    let mut listed: Vec<&str> = (sums.lines())
        .filter_map(|line| line.split_whitespace().nth(1))
        .filter(|name| *name != "SHA256SUMS")
        .collect();
    listed.sort_unstable();
    wanted.sort_unstable();
    assert_eq!(listed, wanted);
    let _ = std::fs::remove_dir_all(&temp);
}

#[test]
fn release_and_nexus_workflows_enforce_studio_packaging_invariants() {
    approved_tests::init_stage_plugins();
    let root = xtask::repo_root();
    let release_yml =
        std::fs::read_to_string(root.join(".github/workflows/release.yml")).expect("release.yml");

    let package_job = job_section(&release_yml, "package", Some("studio"));
    let studio_job = job_section(&release_yml, "studio", Some("sim"));
    let release_job = job_section(&release_yml, "release", None);

    assert!(
        package_job.contains("shared-key: dist-fat-v3"),
        "package job must keep dist-fat-v3 rust-cache key"
    );
    assert_clears_packages_after_upload("package", package_job);

    for expected in [
        // A tag builds Studio, and a run by hand only when somebody asks.
        "if: github.event_name != 'workflow_dispatch' || inputs.studio",
        "cargo xtask dist --studio",
        "shared-key: studio-dist-fat-v3",
        "workspaces: \". -> target/studio\"",
        "! compgen -G \"kjk-v*\"",
        "*-macos-aarch64|*-windows-x86_64|*-linux-x86_64",
        "docs/skills/kjk-mod-tier1.md",
        "kjk Studio.app:kjk-studio",
        "Vjacheslav Trushkin",
        "Permission is hereby granted, free of charge",
    ] {
        assert!(
            studio_job.contains(expected),
            "studio job in release.yml missing expected configuration: {expected}"
        );
    }
    assert!(
        !studio_job.contains("shared-key: dist-fat-v3"),
        "studio job must not reuse package's shared-key: dist-fat-v3"
    );
    assert_clears_packages_after_upload("studio", studio_job);

    for expected in [
        "needs: [package, studio, sim]",
        "STUDIO_RESULT: ${{ needs.studio.result }}",
        "if [ \"$STUDIO_RESULT\" != \"skipped\" ]",
        "packages/kjk-studio-",
    ] {
        assert!(
            release_job.contains(expected),
            "release job in release.yml missing expected configuration: {expected}"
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
