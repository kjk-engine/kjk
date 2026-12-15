//! `cargo kjk-dev` and `cargo studio-dev`: builds of `kjk` and `kjk-studio`
//! for look work (docs/BUILD.md, "A build for look work").
//!
//! In the release profile, rustc runs its local ThinLTO over all of a
//! crate's code generation units after every edit, however small. For the
//! game that is most of what a one-line edit costs. These builds turn it
//! off (`-C lto=off`) for the workspace's own crates only, through cargo's
//! workspace wrapper, which is this program itself. The dependencies keep
//! their release flags, so they are the release build's own files.
//!
//! The build goes into `target/dev/`, never `target/release/`: a release
//! build must never pick up a crate built without ThinLTO. When
//! `target/dev/release` is missing, it starts as a copy of
//! `target/release` (an APFS clone on macOS), so no dependency is compiled
//! again. The programs also read their shaders from disk (`disk-shaders`).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// Set for the inner cargo, so that this program knows it runs as cargo's
/// workspace wrapper.
const AS_WRAPPER: &str = "KJK_DEV_BUILD_WRAPPER";

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if std::env::var_os(AS_WRAPPER).is_some() {
        return wrap_rustc(&args);
    }
    match build(&args) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("dev-build: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Runs rustc as cargo asked, without local ThinLTO. Cargo passes rustc's
/// path first. A `RUSTC_WRAPPER` such as sccache, which cargo puts in front
/// of this program, may call it with rustc's arguments alone.
fn wrap_rustc(args: &[OsString]) -> ExitCode {
    let names_rustc = args.first().is_some_and(|first| {
        Path::new(first)
            .file_stem()
            .is_some_and(|stem| stem.to_string_lossy().starts_with("rustc"))
    });
    let (rustc, rest) = match args.split_first() {
        Some((first, rest)) if names_rustc => (first.clone(), rest),
        _ => (OsString::from("rustc"), args),
    };
    let status = Command::new(rustc)
        .args(rest)
        .args(["-C", "lto=off"])
        .status();
    exit_code(status)
}

fn build(args: &[OsString]) -> Result<ExitCode, String> {
    let (program, rest) = args
        .split_first()
        .ok_or("say which program to build: kjk or studio")?;
    let package: &[&str] = match program.to_str() {
        Some("kjk") => &["-p", "launcher", "--bin", "kjk"],
        Some("studio") => &["-p", "studio"],
        _ => return Err("say which program to build: kjk or studio".into()),
    };
    let target = target_folder();
    let dev = target.join("dev");
    let release = target.join("release");
    let started = dev.join("release");
    if !started.is_dir() {
        if !release.join(".fingerprint").is_dir() {
            return Err(format!(
                "{} holds no release build to start from. Build once with \
                 `cargo build --release` first, or the first build compiles \
                 every dependency again.",
                release.display()
            ));
        }
        copy_release(&release, &started)?;
    }
    let me = std::env::current_exe().map_err(|error| format!("this program's path: {error}"))?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(cargo)
        .args(["build", "--release", "--target-dir"])
        .arg(&dev)
        .args(package)
        .args(["--features", "disk-shaders", "--config"])
        .arg(format!(
            "build.rustc-workspace-wrapper={}",
            toml_string(&me.to_string_lossy())
        ))
        .args(rest)
        .env(AS_WRAPPER, "1")
        .status();
    let built = status.as_ref().is_ok_and(std::process::ExitStatus::success);
    let code = exit_code(status);
    if built {
        let name = if package[1] == "studio" {
            "kjk-studio"
        } else {
            "kjk"
        };
        eprintln!("dev-build: {}", started.join(name).display());
    }
    Ok(code)
}

/// The folder cargo builds into: `CARGO_TARGET_DIR`, or the workspace's
/// `target`.
fn target_folder() -> PathBuf {
    match std::env::var_os("CARGO_TARGET_DIR") {
        Some(folder) if !folder.is_empty() => PathBuf::from(folder),
        _ => {
            let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
            let workspace = crate_folder.ancestors().nth(2).unwrap_or(crate_folder);
            workspace.join("target")
        }
    }
}

/// Copies the release build into the development folder, without its
/// incremental state, which a copy never reuses.
fn copy_release(release: &Path, to: &Path) -> Result<(), String> {
    eprintln!(
        "dev-build: {} starts as a copy of {}",
        to.display(),
        release.display()
    );
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("making {}: {error}", parent.display()))?;
    }
    // On macOS an APFS clone takes seconds and no disk. Elsewhere a copy
    // that shares blocks when the file system can.
    let mut copy = if cfg!(target_os = "macos") {
        let mut copy = Command::new("/bin/cp");
        copy.arg("-c").arg("-R");
        copy
    } else if cfg!(windows) {
        let mut copy = Command::new("xcopy");
        copy.args(["/E", "/I", "/Q", "/H"]);
        copy
    } else {
        let mut copy = Command::new("cp");
        copy.arg("--reflink=auto").arg("-R");
        copy
    };
    let copied = copy.arg(release).arg(to).status();
    if !copied.is_ok_and(|status| status.success()) {
        return Err(format!(
            "copying {} to {} failed",
            release.display(),
            to.display()
        ));
    }
    let incremental = to.join("incremental");
    if incremental.is_dir() {
        std::fs::remove_dir_all(&incremental)
            .map_err(|error| format!("removing {}: {error}", incremental.display()))?;
    }
    Ok(())
}

/// A TOML basic string, for cargo's `--config`.
fn toml_string(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for c in text.chars() {
        match c {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

fn exit_code(status: std::io::Result<std::process::ExitStatus>) -> ExitCode {
    match status {
        Ok(status) => match status.code() {
            Some(0) => ExitCode::SUCCESS,
            Some(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
            None => ExitCode::FAILURE,
        },
        Err(error) => {
            eprintln!("dev-build: {error}");
            ExitCode::FAILURE
        }
    }
}
