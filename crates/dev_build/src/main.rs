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
//!
//! On macOS each program carries an Info.plist with a bundle identifier of
//! its own (`io.github.kjk.dev` and `io.github.kjk.dev.studio`), written
//! into the program by the linker. Metal then keeps a shader cache folder
//! for it alone. A bare program shares Metal's one folder with every
//! other program on the Mac that has no bundle identifier, and that folder
//! missed often: a start paid up to 7 s of Metal compiles that a cache of
//! its own reduces to nothing.
//!
//! On macOS each program is also signed again by `codesign` right after its
//! link. macOS checks every program it has not run before, once per file,
//! and every link makes a new file. In our measurements, a program signed
//! again by `codesign` passed that check faster than one that kept the
//! linker's own ad hoc signature (docs/BUILD.md, "The first launch of a new
//! program"). `KJK_DEV_STRIP_SYMBOLS=1` also leaves the local symbols out of
//! the programs, which makes them smaller, at the cost of function names in
//! a panic's backtrace.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// Set for the inner cargo, so that this program knows it runs as cargo's
/// workspace wrapper. Its value is the folder that holds the programs'
/// Info.plist files.
const AS_WRAPPER: &str = "KJK_DEV_BUILD_WRAPPER";

/// Set to 1 by a person or a script to leave the local symbols out of the
/// programs (`-Wl,-x`). Its value is passed on to the wrapper.
const STRIP_SYMBOLS: &str = "KJK_DEV_STRIP_SYMBOLS";

/// The programs that get an Info.plist of their own: rustc's crate name of
/// each and its bundle identifier.
const BUNDLES: [(&str, &str); 2] = [
    ("kjk", "io.github.kjk.dev"),
    ("kjk_studio", "io.github.kjk.dev.studio"),
];

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if let Some(plists) = std::env::var_os(AS_WRAPPER) {
        return wrap_rustc(&args, Path::new(&plists));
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
/// of this program, may call it with rustc's arguments alone. On macOS the
/// link of `kjk` and `kjk-studio` also writes the program's Info.plist from
/// `plists` into it, and the program is then signed again (`sign`).
fn wrap_rustc(args: &[OsString], plists: &Path) -> ExitCode {
    let names_rustc = args.first().is_some_and(|first| {
        Path::new(first)
            .file_stem()
            .is_some_and(|stem| stem.to_string_lossy().starts_with("rustc"))
    });
    let (rustc, rest) = match args.split_first() {
        Some((first, rest)) if names_rustc => (first.clone(), rest),
        _ => (OsString::from("rustc"), args),
    };
    let mut rustc = Command::new(rustc);
    rustc.args(rest).args(["-C", "lto=off"]);
    let parsed = RustcArgs::parse(rest);
    let program = parsed.program().filter(|_| cfg!(target_os = "macos"));
    if let Some(name) = program {
        let plist = plists.join(format!("{name}.plist"));
        rustc.arg("-C").arg(format!(
            "link-arg=-Wl,-sectcreate,__TEXT,__info_plist,{}",
            plist.display()
        ));
        if strip_symbols() {
            rustc.args(["-C", "link-arg=-Wl,-x"]);
        }
    }
    let status = rustc.status();
    if program.is_some() && status.as_ref().is_ok_and(std::process::ExitStatus::success) {
        sign(&parsed);
    }
    exit_code(status)
}

/// Whether `KJK_DEV_STRIP_SYMBOLS` asks for the programs without their
/// local symbols.
fn strip_symbols() -> bool {
    std::env::var(STRIP_SYMBOLS).is_ok_and(|value| value == "1")
}

/// Signs the program that rustc, called with `rustc`, just linked with an
/// ad hoc signature of `codesign`'s, in place of the linker's. Cargo then
/// copies it to where it is run. A failure is said loudly and leaves the
/// program as the linker signed it, which runs as well.
fn sign(rustc: &RustcArgs) {
    let Some(program) = rustc.output() else {
        eprintln!(
            "dev-build: WARNING: the program was not signed again, as rustc was not \
             given --out-dir and --crate-name. It keeps the linker's signature and \
             runs, but its first launch may take longer."
        );
        return;
    };
    let signed = Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(&program)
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

/// What the wrapper reads of rustc's arguments.
struct RustcArgs {
    /// Every value of `--crate-name`.
    crate_names: Vec<String>,
    /// Every value of `--crate-type`, a list split at its commas.
    crate_types: Vec<String>,
    /// The value of `--out-dir`.
    out_dir: Option<String>,
    /// The value of `-C extra-filename=`.
    extra_filename: Option<String>,
}

impl RustcArgs {
    fn parse(args: &[OsString]) -> Self {
        let mut parsed = RustcArgs {
            crate_names: Vec::new(),
            crate_types: Vec::new(),
            out_dir: None,
            extra_filename: None,
        };
        for pair in args.windows(2) {
            let value = pair[1].to_string_lossy();
            match pair[0].to_str() {
                Some("--crate-name") => parsed.crate_names.push(value.into_owned()),
                Some("--crate-type") => {
                    (parsed.crate_types).extend(value.split(',').map(str::to_string));
                }
                Some("--out-dir") if parsed.out_dir.is_none() => {
                    parsed.out_dir = Some(value.into_owned());
                }
                Some("-C") if parsed.extra_filename.is_none() => {
                    let extra = value.strip_prefix("extra-filename=");
                    parsed.extra_filename = extra.map(str::to_string);
                }
                _ => {}
            }
        }
        parsed
    }

    /// The crate name when rustc builds one of `BUNDLES`' programs.
    fn program(&self) -> Option<&'static str> {
        if !self.crate_types.iter().any(|kind| kind == "bin") {
            return None;
        }
        BUNDLES
            .iter()
            .map(|(name, _)| *name)
            .find(|name| self.crate_names.iter().any(|given| given == name))
    }

    /// The file rustc writes the program to: `<out-dir>/<crate
    /// name><extra-filename>`.
    fn output(&self) -> Option<PathBuf> {
        let folder = self.out_dir.as_ref()?;
        let name = self.crate_names.first()?;
        let extra = self.extra_filename.as_deref().unwrap_or("");
        Some(Path::new(folder).join(format!("{name}{extra}")))
    }
}

/// Whether the program at `path` carries an Info.plist. A Mach-O file
/// lists its sections' names in its load commands, at its start.
fn has_plist(path: &Path) -> bool {
    use std::io::Read;
    let mut start = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(256 * 1024).read_to_end(&mut start))
        .is_ok_and(|_| start.windows(12).any(|bytes| bytes == b"__info_plist"))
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
    let plists = dev.join("plists");
    if cfg!(target_os = "macos") {
        write_plists(&plists)?;
    }
    let name = if package[1] == "studio" {
        "kjk-studio"
    } else {
        "kjk"
    };
    let program_path = started.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if cfg!(target_os = "macos") {
        relink_on_strip_change(&started, name)?;
    }
    if cfg!(target_os = "macos") && program_path.is_file() && !has_plist(&program_path) {
        // Built before the programs carried an Info.plist: cargo does not
        // know the link changed, so it links the program again only if
        // rustc's own output in `deps` is gone. Without it, cargo would put
        // the old program back from there.
        remove_program(&started, name)?;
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
        .env(AS_WRAPPER, &plists)
        .status();
    let built = status.as_ref().is_ok_and(std::process::ExitStatus::success);
    let code = exit_code(status);
    if built {
        eprintln!("dev-build: {}", program_path.display());
    }
    Ok(code)
}

/// Makes cargo link the program `name` in `folder` again when
/// `KJK_DEV_STRIP_SYMBOLS` asks for another choice than the one its last
/// link made. The file `strip-symbols-<name>` beside the program holds that
/// choice, one for each program, so deleting the folder takes the record
/// with it. A program with no such file was linked with its symbols. Cargo
/// does not see the choice, since only this program's wrapper passes it to
/// the linker. The other program is left as it is, and its own choice is
/// checked when it is built.
fn relink_on_strip_change(folder: &Path, name: &str) -> Result<(), String> {
    let record = folder.join(format!("strip-symbols-{name}"));
    let wanted = if strip_symbols() { "on" } else { "off" };
    let had = std::fs::read_to_string(&record).unwrap_or_else(|_| "off".into());
    if had.trim() == wanted {
        return Ok(());
    }
    remove_program(folder, name)?;
    std::fs::write(&record, wanted)
        .map_err(|error| format!("writing {}: {error}", record.display()))
}

/// Removes the program `name` from the build folder `folder`, and rustc's
/// outputs of its crate in `deps` (`kjk-<hash>`, without an extension), so
/// that cargo links it again. A file that is already gone counts as
/// removed.
fn remove_program(folder: &Path, name: &str) -> Result<(), String> {
    let crate_name = name.replace('-', "_");
    let mut doomed = vec![folder.join(name)];
    let deps = folder.join("deps");
    let listed = match std::fs::read_dir(&deps) {
        Ok(listed) => listed,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return remove_files(doomed),
        Err(error) => return Err(format!("reading {}: {error}", deps.display())),
    };
    for entry in listed.flatten() {
        let path = entry.path();
        let file = entry.file_name().to_string_lossy().into_owned();
        let ours = file
            .strip_prefix(&crate_name)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|hash| !hash.is_empty() && hash.chars().all(|c| c.is_ascii_hexdigit()));
        if ours && path.extension().is_none() {
            doomed.push(path);
        }
    }
    remove_files(doomed)
}

/// Removes every file of `paths`. A file that is already gone counts as
/// removed, as another build may have removed it first.
fn remove_files(paths: Vec<PathBuf>) -> Result<(), String> {
    for path in paths {
        match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("removing {}: {error}", path.display()));
            }
            _ => {}
        }
    }
    Ok(())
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
/// incremental state, which a copy never reuses. The copy is made in a
/// folder beside `to` and renamed once it is complete, so a copy that is
/// stopped or fails never leaves `to` half filled.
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
    let copying = to.with_extension("copying");
    let clear = |folder: &Path| -> Result<(), String> {
        if folder.exists() {
            std::fs::remove_dir_all(folder)
                .map_err(|error| format!("removing {}: {error}", folder.display()))?;
        }
        Ok(())
    };
    clear(&copying)?;
    // On macOS an APFS clone takes seconds and no disk. A volume that is not
    // APFS refuses the clone, and the files are then copied. Elsewhere a copy
    // that shares blocks when the file system can.
    let copied = if cfg!(target_os = "macos") {
        let cloned = Command::new("/bin/cp")
            .args(["-c", "-R"])
            .arg(release)
            .arg(&copying)
            .status()
            .is_ok_and(|status| status.success());
        cloned || {
            eprintln!("dev-build: the files cannot be cloned here, so they are copied");
            clear(&copying)?;
            Command::new("/bin/cp")
                .arg("-R")
                .arg(release)
                .arg(&copying)
                .status()
                .is_ok_and(|status| status.success())
        }
    } else if cfg!(windows) {
        Command::new("xcopy")
            .args(["/E", "/I", "/Q", "/H"])
            .arg(release)
            .arg(&copying)
            .status()
            .is_ok_and(|status| status.success())
    } else {
        Command::new("cp")
            .args(["--reflink=auto", "-R"])
            .arg(release)
            .arg(&copying)
            .status()
            .is_ok_and(|status| status.success())
    };
    if !copied {
        clear(&copying)?;
        return Err(format!(
            "copying {} to {} failed",
            release.display(),
            to.display()
        ));
    }
    clear(&copying.join("incremental"))?;
    std::fs::rename(&copying, to).map_err(|error| {
        format!(
            "renaming {} to {}: {error}",
            copying.display(),
            to.display()
        )
    })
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
