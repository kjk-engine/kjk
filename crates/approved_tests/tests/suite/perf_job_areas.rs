//! The perf server's area files (`crates/perf_job`). An area may name a mod
//! profile file, which the server is started with as `kjk --profile`, so
//! that its mods give the area's look file, surroundings picture and
//! texture maps. A relative path is taken from the area file's folder.

use std::path::Path;

use perf_job::Area;

#[test]
fn perf_job_area_profile() {
    approved_tests::init_stage_plugins();
    let file = Path::new("/tools/perf/areas/301nar.json");
    let area = Area::parse(
        r#"{"module": "301nar", "settings": "settings.json", "profile": "../slice/profile-mods.toml"}"#,
        file,
    )
    .expect("the area file parses");
    assert_eq!(
        area.profile.as_deref(),
        Some(Path::new("/tools/perf/areas/../slice/profile-mods.toml")),
        "a relative profile path is taken from the area file's folder"
    );
    assert_eq!(
        area.settings.as_deref(),
        Some(Path::new("/tools/perf/areas/settings.json"))
    );
    // The path is joined to the area file's folder, so its separator is the
    // system's own: a backslash on Windows.
    assert_eq!(
        area.profile_args(),
        [
            std::ffi::OsString::from("--profile"),
            Path::new("/tools/perf/areas")
                .join("../slice/profile-mods.toml")
                .into_os_string(),
        ],
        "the server is started with the profile"
    );

    let absolute = Area::parse(
        r#"{"module": "301nar", "profile": "/mods/profile-mods.toml"}"#,
        file,
    )
    .expect("the area file parses");
    assert_eq!(
        absolute.profile.as_deref(),
        Some(Path::new("/mods/profile-mods.toml"))
    );

    let bare = Area::parse(r#"{"module": "tar_m02ae"}"#, file).expect("the area file parses");
    assert!(bare.profile.is_none());
    assert!(
        bare.profile_args().is_empty(),
        "an area without a profile starts the server on the bare install"
    );
}
