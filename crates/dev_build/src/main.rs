//! `cargo kjk-dev` and `cargo studio-dev`: builds of `kjk` and `kjk-studio`
//! for look work (docs/BUILD.md, "A build for look work").
//!
//! In the release profile, rustc runs its local ThinLTO over all of a
//! crate's code generation units after every edit, however small. These
//! builds turn it off (`-C lto=off`) for our own crates only. The outside
//! crates and `third_party/` keep their release flags, so a compile cache
//! shares them with the release build. This program does it as cargo's
//! `RUSTC_WRAPPER`, and then calls the wrapper that was set before, such as
//! kache. It is not a workspace wrapper, because kache stores nothing that
//! is built through one. The programs also read their shaders from disk
//! (`disk-shaders`).
//!
//! Cargo builds into `target/fast/release/`. The finished program is then copied to
//! `target/dev/release/`, where scripts and people run it from.
//!
//! On macOS each program carries an Info.plist with a bundle identifier of
//! its own (`io.github.kjk.dev` and `io.github.kjk.dev.studio`), written
//! into the program by the linker. Metal then keeps a shader cache folder
//! for it alone. A bare program shares Metal's one folder with every
//! other program on the Mac that has no bundle identifier, and that folder
//! missed often: a start paid up to 7 s of Metal compiles that a cache of
//! its own reduces to nothing.
//!
//! On macOS the copy is also signed again by `codesign`. macOS checks every
//! program it has not run before, once per file, and every link makes a new
//! file. In our measurements, a program signed again by `codesign` passed
//! that check faster than one that kept the linker's own ad hoc signature
//! (docs/BUILD.md, "The first launch of a new program").
//! `KJK_DEV_STRIP_SYMBOLS=1` also leaves the local symbols out of the
//! programs, which makes them smaller, at the cost of function names in a
//! panic's backtrace.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// Set for the inner cargo, so that this program knows it runs as cargo's
/// `RUSTC_WRAPPER`. Its value is the wrapper to call next, or empty.
const AS_WRAPPER: &str = "KJK_DEV_BUILD_WRAPPER";

/// Set to 1 by a person or a script to leave the local symbols out of the
/// programs (`-Wl,-x`).
const STRIP_SYMBOLS: &str = "KJK_DEV_STRIP_SYMBOLS";

/// The programs that get an Info.plist of their own: the name of each
/// Info.plist file and its bundle identifier.
const BUNDLES: [(&str, &str); 2] = [
    ("kjk", "io.github.kjk.dev"),
    ("kjk_studio", "io.github.kjk.dev.studio"),
];

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(next) = std::env::var_os(AS_WRAPPER) {
        return wrap_rustc(&args, &next);
    }
    match build(&args) {
        Ok(code) => code,
        Err(why) => {
            eprintln!("dev-build: {why}");
            ExitCode::FAILURE
        }
    }
}

/// Runs rustc through the wrapper `next`, if there is one, and adds
/// `-C lto=off` when it compiles one of our own crates.
fn wrap_rustc(args: &[OsString], next: &OsString) -> ExitCode {
    let mut words = args.iter();
    let mut rustc = if next.is_empty() {
        let Some(rustc) = words.next() else {
            return ExitCode::FAILURE;
        };
        Command::new(rustc)
    } else {
        Command::new(next)
    };
    rustc.args(words).env_remove(AS_WRAPPER);
    // Cargo's own question about the compiler names its crate `___`.
    let compiles = args
        .windows(2)
        .any(|pair| pair[0] == "--crate-name" && pair[1] != "___");
    if compiles && is_ours() {
        rustc.args(["-C", "lto=off"]);
    }
    exit_code(rustc.status())
}

/// Whether cargo compiles one of our own crates: one that is neither in
/// cargo's folder of downloaded crates nor in `third_party/`.
fn is_ours() -> bool {
    let Some(folder) = std::env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from) else {
        return false;
    };
    let downloaded = cargo_home().is_some_and(|home| folder.starts_with(home));
    !downloaded && !folder.iter().any(|part| part == "third_party")
}

/// Cargo's own folder.
fn cargo_home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))?;
            Some(Path::new(&home).join(".cargo"))
        })
}

/// The compiler wrapper to call after this one: `RUSTC_WRAPPER`, or the
/// `build.rustc-wrapper` of cargo's configuration.
fn next_wrapper(cargo: &OsString) -> OsString {
    if let Some(set) = std::env::var_os("RUSTC_WRAPPER") {
        return set;
    }
    let asked = Command::new(cargo)
        .args([
            "config",
            "get",
            "--format",
            "json-value",
            "build.rustc-wrapper",
        ])
        .env("RUSTC_BOOTSTRAP", "1")
        .args(["-Z", "unstable-options"])
        .output();
    match asked {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .trim()
            .trim_matches('"')
            .into(),
        _ => OsString::new(),
    }
}

/// Whether `KJK_DEV_STRIP_SYMBOLS` asks for the programs without their
/// local symbols.
fn strip_symbols() -> bool {
    std::env::var(STRIP_SYMBOLS).is_ok_and(|value| value == "1")
}

/// Signs `program` with an ad hoc signature of `codesign`'s, in place of the
/// linker's. A failure is said loudly and leaves the program as the linker
/// signed it, which runs as well.
fn sign(program: &Path) {
    let signed = Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(program)
        .output();
    let why = match signed {
        Ok(out) if out.status.success() => return,
        Ok(out) => String::from_utf8_lossy(&out.stderr).trim().to_string(),
        Err(error) => error.to_string(),
    };
    eprintln!(
        "dev-build: WARNING: codesign did not sign {} again ({why}). The program \
         keeps the linker's signature and runs, but its first launch may take \
         longer.",
        program.display()
    );
}

/// Writes each program's Info.plist into `folder`, with its bundle
/// identifier. A file that already holds the same text is left alone, so
/// its time does not change.
fn write_plists(folder: &Path) -> Result<(), String> {
    std::fs::create_dir_all(folder)
        .map_err(|error| format!("making {}: {error}", folder.display()))?;
    for (name, id) in BUNDLES {
        let text = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
             \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\"><dict>\n\
             <key>CFBundleIdentifier</key><string>{id}</string>\n\
             <key>CFBundleName</key><string>{name}</string>\n\
             </dict></plist>\n"
        );
        let path = folder.join(format!("{name}.plist"));
        if std::fs::read_to_string(&path).is_ok_and(|had| had == text) {
            continue;
        }
        std::fs::write(&path, text)
            .map_err(|error| format!("writing {}: {error}", path.display()))?;
    }
    Ok(())
}

fn build(args: &[OsString]) -> Result<ExitCode, String> {
    let (program, rest) = args
        .split_first()
        .ok_or("say which program to build: kjk or studio")?;
    let (package, name, bundle) = match program.to_str() {
        Some("kjk") => ("launcher", "kjk", "kjk"),
        Some("studio") => ("studio", "kjk-studio", "kjk_studio"),
        _ => return Err("say which program to build: kjk or studio".into()),
    };
    let target = target_folder();
    let run_from = target.join("dev/release");
    std::fs::create_dir_all(&run_from)
        .map_err(|error| format!("making {}: {error}", run_from.display()))?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let me = std::env::current_exe().map_err(|error| format!("this program's path: {error}"))?;
    let next = next_wrapper(&cargo);
    let mut command = Command::new(cargo);
    command
        .env("RUSTC_WRAPPER", me)
        .env(AS_WRAPPER, next)
        // As a variable and not as `--target-dir`: kache reads this variable
        // to leave the build folder's path out of its keys.
        .env("CARGO_TARGET_DIR", target.join("fast"))
        .args(["rustc", "--release"])
        .args(["-p", package, "--bin", name, "--features", "disk-shaders"])
        .args(rest);
    if cfg!(target_os = "macos") {
        let plists = target.join("dev/plists");
        write_plists(&plists)?;
        command.args(["--", "-C"]).arg(format!(
            "link-arg=-Wl,-sectcreate,__TEXT,__info_plist,{}",
            plists.join(format!("{bundle}.plist")).display()
        ));
        if strip_symbols() {
            command.args(["-C", "link-arg=-Wl,-x"]);
        }
    }
    let status = command.status();
    let built = status.as_ref().is_ok_and(std::process::ExitStatus::success);
    if built {
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let program = install(&target.join("fast/release"), &run_from, &file)?;
        eprintln!("dev-build: {}", program.display());
    }
    Ok(exit_code(status))
}

/// Copies the program `file` and the shared libraries beside it from `built`
/// to `run_from`, and on macOS signs the program again. The program is
/// written beside its place and renamed, so one that is running keeps its
/// own file. A program that has not changed since the last copy is left
/// alone, so macOS does not check it again.
fn install(built: &Path, run_from: &Path, file: &str) -> Result<PathBuf, String> {
    let copy = |from: &Path, to: &Path| {
        std::fs::copy(from, to)
            .map_err(|error| format!("copying {} to {}: {error}", from.display(), to.display()))
    };
    let listed = std::fs::read_dir(built)
        .map_err(|error| format!("reading {}: {error}", built.display()))?;
    for path in listed.flatten().map(|entry| entry.path()) {
        let library = path
            .extension()
            .is_some_and(|kind| kind == "dylib" || kind == "dll" || kind == "so");
        if let Some(name) = path.file_name().filter(|_| library) {
            let to = run_from.join(name);
            if modified(&to) < modified(&path) {
                copy(&path, &to)?;
            }
        }
    }
    let from = built.join(file);
    let program = run_from.join(file);
    if modified(&program) >= modified(&from) && modified(&program).is_some() {
        return Ok(program);
    }
    let copying = run_from.join(format!("{file}.copying"));
    copy(&from, &copying)?;
    if cfg!(target_os = "macos") {
        sign(&copying);
    }
    // `fs::copy` may keep the time of the build, and the check above needs
    // the time of the copy.
    std::fs::File::options()
        .write(true)
        .open(&copying)
        .and_then(|copied| copied.set_modified(std::time::SystemTime::now()))
        .map_err(|error| format!("dating {}: {error}", copying.display()))?;
    std::fs::rename(&copying, &program)
        .map_err(|error| format!("renaming {}: {error}", copying.display()))?;
    Ok(program)
}

/// When a file was last written, or `None` when it is not there.
fn modified(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path)
        .and_then(|file| file.modified())
        .ok()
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
