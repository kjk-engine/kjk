//! `cargo xtask dist`: the player's build of this machine's OS, packed
//! (docs/RELEASE.md). `kjk` built with the `dist` profile and without the
//! verbs that check and measure or Steam (`--no-default-features`: nothing
//! but MIT code and the crates' own licences ships), with WASM mods
//! (`--features wasm-mods`), then staged with the
//! player's readme, the licences and the crates' licences (`cargo about`,
//! `about.toml`) and packed:
//! - Windows: `kjk-<version>-windows-<arch>.zip`, the folder inside;
//! - macOS: `kjk.app` with its icon (unsigned: the readme says how to
//!   open it), in
//!   `kjk-<version>-macos-<arch>.tar.gz`;
//! - Linux (the Steam Deck too): `kjk-<version>-linux-<arch>.tar.gz`.
//!
//! The save editor (`kjk-save-editor`, `crates/save_editor`) is built from
//! the same commit in a cargo run of its own (so kjk's build is the same
//! with or without it) and staged beside kjk: `kjk Save Editor.app` on
//! macOS, with its own `THIRD-PARTY-LICENSES-save-editor.html`.
//!
//! Everything goes to `target/packages/` (or `--out <dir>`). `--skip-build`
//! packs the programs the last run built; `--pgo <profile>` builds kjk with a
//! profile `cargo xtask pgo` made (docs/RELEASE.md, "A profile-guided build").
//!
//! `--studio` packs kjk Studio instead, in a package of its own
//! (`kjk-studio-<os>-<arch>-<version>`), so the player's package stays the
//! same with or without it. It holds kjk Studio (`kjk-studio`, `crates/studio`,
//! `docs/modding-sdk/studio/GUIDE.md`), a sibling `kjk` for Studio to start,
//! the light rule data (`data/lights`), the Modding SDK documents
//! (`docs/modding-sdk/`), the AI agent instruction files (`docs/skills/` and
//! `skills/`), a README, and the licence notices (including the MIT copyright
//! and permission notice for the embedded `line-md` marker icons from
//! `crates/kjk_studio/icons/LICENSE.md`). That `kjk` is built as the player's is,
//! with the four verbs Studio runs added (`editor_tools`: `detail-bake`,
//! `collision audit`, `try-script` and `try-conversation`), so a release's
//! Studio plays, bakes, audits and tries as a build from source does. Both
//! programs are built sequentially in `target/studio`, because both link Bevy
//! and two concurrent fat-LTO links exceed a CI runner's memory. `--studio`
//! takes neither `--dlss` nor `--pgo`.
//!
//! `--dlss` (Windows and Linux) builds kjk with the `dlss` feature against
//! NVIDIA's SDK in `DLSS_SDK` (docs/BUILD.md) and stages beside it what
//! NVIDIA lets a program ship: the signed release DLSS library (never the
//! SDK's development ones), the SDK's licence and the third-party notices
//! of its programming guide (section 9.5 on), read out of the PDF by
//! `pdftotext`.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{git, repo_root};

/// The Windows package's menu of graphics tests (`KJK_LEGACY_BLEND`), which
/// a player starts with a double-click and can read in Notepad.
const AMD_GRAPHICS_TEST: &str = include_str!("amd_graphics_test.bat");

/// What the player reads first, beside the program.
const PLAYERS_README: &str = "\
kjk
========

Knights of the Old Republic's worlds, story and dialogue with Jedi Academy's
movement, lightsabers and the Force, and co-op.

kjk plays from your own copies of three games, which it only ever
reads:
  - Star Wars: Knights of the Old Republic (the campaign)
  - Star Wars Jedi Knight: Jedi Academy (movement, sabers and the Force)
  - Star Wars: Knights of the Old Republic II (the look of the menus)
No game data comes with kjk.

Starting
--------
Windows:  run kjk.exe.
Linux:    run ./kjk.
Steam Deck: in Desktop Mode, add kjk to Steam (Games, Add a Non-Steam
          Game), then start it from Game Mode: there Steam hands it the
          Deck's controls as a gamepad. Started from Desktop Mode it gets
          them as a keyboard and mouse instead.
macOS:    the app is not signed by a known developer, so macOS refuses it
          the first time. Open it once, choose Done, then in System
          Settings → Privacy & Security choose Open Anyway (on macOS 14
          and older: right-click kjk.app, choose Open, then Open
          again). Or run this once in Terminal from the folder it is in:
              xattr -dr com.apple.quarantine kjk.app
          The same goes for kjk Save Editor.app:
              xattr -dr com.apple.quarantine \"kjk Save Editor.app\"

The first start opens the setup: Steam and GOG installs are found by
themselves; locate any other. KOTOR's shared data is then read once (a few
seconds), and the game starts. `kjk setup` opens the setup again.

Where things are kept
---------------------
Settings, saves and the last few runs' logs (send these with a bug report):
  Windows  %APPDATA%\\kjk
  macOS    ~/Library/Application Support/kjk
  Linux    ~/.config/kjk
Imported game data (safe to delete; it is made again):
  Windows  %LOCALAPPDATA%\\kjk
  macOS    ~/Library/Caches/kjk
  Linux    ~/.cache/kjk

Save editor
-----------
kjk-save-editor (kjk Save Editor.app on macOS) opens a kjk save to change
it: give a character another weapon, a modded item or a Force power, set
credits, stats, quests and story flags, or fix a save (a stuck quest, a
missing companion, lost gear). It finds kjk's saves and your games by
itself. Every change is listed and can be undone, the save is checked
before it is written, and the save as it was is kept beside it
(<id>.backup-<time>). On the Steam Deck it runs in Desktop Mode.

Importing a save of the original games
--------------------------------------
The save editor can turn a save of the original KOTOR or KOTOR 2 into a
kjk save, so you can go on from where you are. It only reads your
original save and never changes it.

1. Open the save editor and press \"Import a KOTOR save…\". The button
   is at the top of the list of kjk saves, beside \"Choose folder…\".
2. A window opens. On its left it lists the saves of KOTOR and KOTOR 2
   that the editor found on this computer, newest first. Each row shows
   the save's picture, its name, the game, the area and the time played.
   If your save is not in the list, press \"Choose folder…\" or
   \"Choose .zip…\" above the list. Then pick the save's own
   folder, such as \"000002 - Game1\", a folder that contains saves, or
   a .zip file that contains a save.
3. Pick a save and press Check. The editor reads the whole save and shows
   a report in four groups. \"Brought over as it was\" lists what comes
   over unchanged. \"Brought over with a difference\" lists what comes
   over changed, and how. \"Not brought over\" lists what is lost. \"Mods\"
   compares the mods of the game that made the save with the mods of
   kjk's install. A line that starts with \"!\" is a warning. Check
   changes nothing. \"Copy the report\" copies the report's text.
4. Press Import. The editor builds the new save and checks it before it
   writes anything. The new save has the original save's name with
   \"(from KOTOR)\" or \"(from KOTOR 2)\" after it. The editor writes it
   into kjk's saves folder and opens it. You can load it in kjk like any
   other save.

The import brings over these things:
  - your character and your companions, with their classes, levels, XP,
    skills, feats, Force powers, equipment, looks and portraits
  - the party, your credits and your items
  - the journal, and the story's progress, which the game keeps in its
    global variables
  - the explored part of each area's map
  - each area your party has visited as you left it: opened doors,
    defeated enemies, emptied containers, the stock of each store and
    the objects that the game's scripts made
  - your party's place in the area it is in

These things do not come over:
  - scripted events that were waiting to happen. A timed event, such as
    a wave of reinforcements, may not happen. Save in a quiet place
    before you import to avoid this.
  - Force powers, stims and other effects that were still running
  - items that lay on the floor
  - the pazaak side deck, the swoop race records, the message log, the
    conversation log, and the game's date and time
  - wounds and new places of creatures in the areas your party has left.
    Those creatures are back at their places with full health when your
    party returns.

A few things come over with a difference. In kjk every companion has the
same XP as your character, while in the original game a companion has
less. A save made in combat brings the enemies back to their places, on
full alert.

Mods. kjk's install can have mods too, from the game's folder or from the
Steam Workshop. The report compares the mods of the game that made your
save with the mods of kjk's install.
  - When the game that made your save had a mod that kjk's install does
    not have, the import goes ahead. The report names the mod and lists
    what is left out. To keep everything, install the mod into the game
    folder kjk uses, or subscribe to it on the Steam Workshop, then import
    the save again.
  - When your party stands in an area that only a mod adds, the import is
    refused. M4-78 from the M4-78 Enhancement Project is one such area.
    Install the mod for kjk, then import the save again.
  - A KOTOR 2 save from a game without mods can be imported into kjk with
    The Sith Lords Restored Content Mod (TSLRCM), but the report warns you
    first. TSLRCM's own readme says that saves made without it do not
    work with it. What TSLRCM adds or changes before your save's point in
    the story will not happen.

When a check fails, nothing is written. Copy the report and post it in
the bug reports on kjk's Discord, so kjk can learn to import that save.

The import also runs from the command line, without a window:
  kjk-save-editor --import \"<save folder or .zip>\" [--saves <folder>] [--check] [--report <file>]
  --saves <folder>   writes the new save into this kjk saves folder
                     instead of kjk's own
  --check            builds and checks the new save, prints the report,
                     and writes nothing
  --report <file>    also writes the report into this file
The exit code is 0 when the import succeeded, 1 when it was refused or a
check failed, and 2 when the command line is wrong. On macOS the program
is kjk Save Editor.app/Contents/MacOS/kjk-save-editor.

Movies need ffmpeg on the PATH; without it they are skipped.

Co-op: friends join by the host's address, as on a LAN; over the internet
the host forwards UDP port 29170.
";

/// What the kjk Studio package says first (`--studio`).
const STUDIO_README: &str = "\
kjk Studio
==========

kjk Studio is the visual editor of the kjk Modding SDK. You use it to
change areas in Star Wars: Knights of the Old Republic or Knights of the
Old Republic II, assemble new maps from KOTOR and Jedi Academy rooms,
place props, collision boxes, lights, and lamps, and write, compile, and
test scripts, conversations, and quests.

kjk Studio reads your own copies of the games, just as kjk does. It
never changes your game folders, and no game data comes with this
package.

What this package holds
-----------------------
This package is separate from the player release of kjk. Unpack it into
a folder of its own, separate from your main kjk player folder, and keep
all of its files together:
  - kjk-studio (kjk Studio.app on macOS): the visual editor.
  - kjk (kjk.app on macOS): a copy of the game that Studio starts for
    test play, lightmap bakes, collision audits, and script or
    conversation trials. This copy includes four commands that are not
    in the player package: detail-bake, collision audit, try-script,
    and try-conversation.
  - data/lights/: the built-in light rules used by Studio and bakes.
  - docs/modding-sdk/: the Modding SDK guides and specifications. Start
    with docs/modding-sdk/README.md and docs/modding-sdk/studio/GUIDE.md.
  - skills/ and docs/skills/: instruction files for AI agents that build
    mods or drive kjk Studio.

Starting
--------
Windows:  run kjk-studio.exe.
Linux:    run ./kjk-studio.
macOS:    the apps are not signed by a known developer, so macOS refuses
          them the first time. Open each app once, choose Done, then in
          System Settings → Privacy & Security choose Open Anyway. Or
          run this once in Terminal from the folder they are in:
              xattr -dr com.apple.quarantine \"kjk Studio.app\" kjk.app

Starting kjk-studio without arguments opens the project and level picker.
Studio finds your games and uses the same settings as kjk.

Mod folders
-----------
Every kjk Studio project is a standard kjk mod folder with a mod.toml
manifest (engine_api = \"0.4\"). You can keep a project in any folder you
choose. By default, new projects are created in:
  Windows  %APPDATA%\\kjk\\studio\\projects\\<mod-id>
  macOS    ~/Library/Application Support/kjk/studio/projects/<mod-id>
  Linux    ~/.config/kjk/studio/projects/<mod-id>

Editor-only settings stay in .kjk-studio/ inside the mod folder, and
computer-specific files (test-play saves, temporary profiles, key
bindings, and recovery copies) stay under kjk's studio folder. To share a
mod, send its folder or a zip file of it. Other players add it in the mod
manager.

The mods of kjk Studio work in kjk only. Studio does not export mods for
the original Star Wars: Knights of the Old Republic or Knights of the Old
Republic II programs.

Importing projects from kjk-editor 0.20.x
-----------------------------------------
kjk no longer loads loose kjk-* files from a game's override/ folder or
old kjk-editor 0.20.x projects. To convert an old project from kjk's
projects folder or an old override/kjk-* export into a kjk mod folder,
click Import old project in the project picker or run:
    kjk-studio import <folder>
See docs/modding-sdk/studio/IMPORT.md for details and the importer's
removal schedule.
";

/// The readme's last word: whose names and code the package holds.
const LEGAL_README: &str = "
Star Wars, Knights of the Old Republic and Jedi Academy are trademarks of
their respective owners; kjk is not affiliated with or endorsed by
them. kjk is MIT licensed (LICENSE); NOTICE credits the projects read
as references, and THIRD-PARTY-LICENSES.html lists the libraries it is
built from (THIRD-PARTY-LICENSES-save-editor.html the save editor's).
";

/// `LEGAL_README` in the kjk Studio package.
const LEGAL_README_STUDIO: &str = "
Star Wars, Knights of the Old Republic and Jedi Academy are trademarks of
their respective owners; kjk is not affiliated with or endorsed by
them. kjk and kjk Studio are MIT licensed (LICENSE.txt). NOTICE.txt
credits the reference projects. It includes the MIT licence notice for
the embedded line-md marker icons, and the SIL Open Font License of the
embedded fonts Geist, Geist Mono and Jost. THIRD-PARTY-LICENSES.html
lists the libraries kjk is built from, and
THIRD-PARTY-LICENSES-studio.html lists kjk Studio's.
";

/// `LEGAL_README` in a package with NVIDIA's files, which LICENSE does not
/// cover.
const LEGAL_README_DLSS: &str = "
Star Wars, Knights of the Old Republic and Jedi Academy are trademarks of
their respective owners; kjk is not affiliated with or endorsed by
them. kjk's own code is MIT licensed (LICENSE); the NVIDIA files are not
(see DLSS below). NOTICE credits the projects read as references, and
THIRD-PARTY-LICENSES.html lists the libraries it is built from
(THIRD-PARTY-LICENSES-save-editor.html the save editor's).
";

/// What the readme adds in a package built with `--dlss`.
const DLSS_README: &str = "
DLSS
----
On an NVIDIA RTX card, Options, Graphics, Advanced, Anti-Aliasing offers
DLAA and DLSS (Quality, Balanced, Performance, Ultra Performance) beside
Off, 2x, 4x and TAA. This build draws through Vulkan where the graphics
driver has it (DirectX 12 otherwise, on Windows). Without an RTX card, or
when the driver does not offer DLSS, those choices are not shown, and a
DLSS choice saved on another machine plays as TAA.
The DLSS library beside kjk (nvngx_dlss.dll on Windows,
libnvidia-ngx-dlss.so.<version> on Linux) is NVIDIA's, under the licence in
NVIDIA-RTX-SDK-LICENSE.txt; NVIDIA-DLSS-NOTICES.txt holds the notices of
the code in it. NVIDIA, RTX and DLSS are trademarks of NVIDIA Corporation.
";

pub fn run(args: &[String]) -> Result<(), String> {
    let mut skip_build = false;
    let mut dlss = false;
    let mut studio = false;
    let mut profile: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--skip-build" => skip_build = true,
            "--dlss" => dlss = true,
            "--studio" => studio = true,
            "--pgo" => {
                let path = args
                    .next()
                    .ok_or("dist: --pgo takes a profile (cargo xtask pgo)")?;
                let path = std::path::absolute(path).map_err(|error| format!("dist: {error}"))?;
                if !path.is_file() {
                    return Err(format!("dist: {} is not a profile", path.display()));
                }
                profile = Some(path);
            }
            "--out" => {
                let path = args.next().ok_or("dist: --out takes an output directory")?;
                let path = std::path::absolute(path).map_err(|error| format!("dist: {error}"))?;
                out_dir = Some(path);
            }
            other => {
                return Err(format!(
                    "dist: unknown option {other} (--skip-build, --dlss, --pgo <profile>, --studio, --out <dir>)"
                ));
            }
        }
    }
    if studio && (dlss || profile.is_some()) {
        return Err(
            "dist: --studio takes neither --dlss nor --pgo: the kjk in kjk Studio's package is built without them"
                .to_string(),
        );
    }
    // The SDK's folder, checked before a build that would need it.
    let dlss_sdk = dlss.then(Dlss::from_env).transpose()?;
    // Every package has FSR (the `fsr` feature), which needs no SDK, and
    // join-code STUN hole-punching (`relay`).
    let kjk_features: &[&str] = if studio {
        &[
            "--no-default-features",
            "--features",
            "wasm-mods,combat-action,combat-rtwp,editor_tools,fsr,relay",
        ]
    } else if dlss {
        &[
            "--no-default-features",
            "--features",
            "wasm-mods,combat-action,combat-rtwp,dlss,fsr,relay",
        ]
    } else {
        &[
            "--no-default-features",
            "--features",
            "wasm-mods,combat-action,combat-rtwp,fsr,relay",
        ]
    };
    // Each program of the package and the features it is built (and its
    // licences read) with: kjk and the save editor in the player's package,
    // kjk Studio and its kjk in the Studio package.
    let programs: [(Program, &[&str]); 2] = if studio {
        [(STUDIO, &[]), (KJK, kjk_features)]
    } else {
        [(KJK, kjk_features), (EDITOR, &[])]
    };
    let root = repo_root();
    let packages = out_dir.unwrap_or_else(|| target_dir(&root).join("packages"));
    create(&packages)?;
    // The licence pages are written while the programs build: `cargo about`
    // reads the crates' manifests and needs no build.
    let mut licences = Vec::new();
    for (program, features) in programs {
        let page = packages.join(program.licences);
        licences.push((third_party_licenses(&root, program, features, &page)?, page));
    }
    if !skip_build {
        let base_flags = existing_rustflags();
        let remaps = remaps(&root);
        // One cargo run each: the editor's crates and features never touch
        // kjk's build. They are built one after the other, so fat LTO gets
        // all of the machine's RAM (critical on 7 GB macOS CI runners)
        // instead of fighting a concurrent link. The player's package builds
        // in the shared target folder; the Studio package builds in
        // `target/studio`, where both programs share their compiled crates.
        for (program, features) in programs {
            // kjk laid out by where a profile says its time goes (`cargo
            // xtask pgo`); a function changed since the profile was made is
            // built as without one, unwarned.
            let mut flags = base_flags.clone();
            flags.extend(remaps.iter().cloned());
            if let Some(profile) = profile.as_ref().filter(|_| program.package == KJK.package) {
                flags.push(format!("-Cprofile-use={}", profile.display()));
                flags.push("-Cllvm-args=-no-pgo-warn-mismatch".to_string());
            }
            let status = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
                .current_dir(&root)
                .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\u{1f}"))
                .args(["build", "--profile", program.profile, "-p", program.package])
                .arg("--target-dir")
                .arg(build_dir(&root, studio))
                .args(features)
                .status()
                .map_err(|error| format!("cargo build: {error}"))?;
            if !status.success() {
                return Err(format!("dist: the build of {} failed", program.package));
            }
        }
    }
    let built = |program: &Program| {
        let built = build_dir(&root, studio)
            .join(program.profile)
            .join(program.file());
        if built.is_file() {
            Ok(built)
        } else {
            Err(format!("dist: {} is not built", built.display()))
        }
    };
    let builds = [built(&programs[0].0)?, built(&programs[1].0)?];

    let version = version()?;
    let os = match std::env::consts::OS {
        "macos" => "macos",
        "windows" => "windows",
        _ => "linux",
    };
    let name = package_name(studio, &version, os, std::env::consts::ARCH);
    let stage = packages.join(&name);
    if stage.exists() {
        std::fs::remove_dir_all(&stage).map_err(|error| format!("{}: {error}", stage.display()))?;
    }
    std::fs::create_dir_all(&stage).map_err(|error| format!("{}: {error}", stage.display()))?;

    for ((program, _), built) in programs.iter().zip(&builds) {
        if os == "macos" {
            let app = stage.join(program.app).join("Contents");
            let binaries = app.join("MacOS");
            create(&binaries)?;
            write(&app.join("Info.plist"), &info_plist(&version, program))?;
            app_icon(&packages, &app.join("Resources"))?;
            copy(built, &binaries.join(program.file()))?;
            sign_ad_hoc(&stage.join(program.app))?;
        } else {
            copy(built, &stage.join(program.file()))?;
        }
    }
    if studio {
        stage_studio_extras(&root, &stage)?;
    } else {
        let readme = match &dlss_sdk {
            Some(sdk) => {
                sdk.stage(&stage)?;
                format!("{PLAYERS_README}{LEGAL_README_DLSS}{DLSS_README}")
            }
            None => format!("{PLAYERS_README}{LEGAL_README}"),
        };
        write(&stage.join("README.txt"), &readme)?;
        if os == "windows" {
            // Windows finds a batch file's labels reliably only when its
            // lines end in CR LF.
            let menu = AMD_GRAPHICS_TEST.replace('\n', "\r\n");
            write(&stage.join("AMD graphics test.bat"), &menu)?;
        }
        copy(&root.join("LICENSE"), &stage.join("LICENSE.txt"))?;
        copy(&root.join("NOTICE"), &stage.join("NOTICE.txt"))?;
        copy_folder(&root.join(MOD_SKILL), &stage.join(MOD_SKILL))?;
    }
    for ((program, _), (mut writing, page)) in programs.into_iter().zip(licences) {
        let status = writing
            .wait()
            .map_err(|error| format!("cargo about: {error}"))?;
        if !status.success() {
            return Err("dist: `cargo about generate` failed; it installs with \
                 `cargo install --locked cargo-about --features cli`"
                .to_string());
        }
        std::fs::rename(&page, stage.join(program.licences))
            .map_err(|error| format!("{}: {error}", page.display()))?;
    }

    let archive = if os == "windows" {
        packages.join(format!("{name}.zip"))
    } else {
        packages.join(format!("{name}.tar.gz"))
    };
    if archive.exists() {
        std::fs::remove_file(&archive)
            .map_err(|error| format!("{}: {error}", archive.display()))?;
    }
    // bsdtar on Windows (10 and later) writes zips with `-a`; elsewhere a
    // gzipped tar keeps the program's executable bit.
    let mut tar = Command::new("tar");
    tar.current_dir(&packages);
    // A tar names no one: its files are owned by number 0 with no user or
    // group name (the builder's login otherwise, in bsdtar on macOS and GNU
    // tar on Linux alike), and macOS adds none of its metadata or extended
    // attributes.
    match os {
        "windows" => {
            tar.args(["-a", "-c"]);
        }
        "macos" => {
            tar.env("COPYFILE_DISABLE", "1").args([
                "-c",
                "-z",
                "--uid=0",
                "--gid=0",
                "--numeric-owner",
                "--no-mac-metadata",
                "--no-xattrs",
                "--no-acls",
            ]);
        }
        _ => {
            tar.args(["-c", "-z", "--owner=0", "--group=0", "--numeric-owner"]);
        }
    }
    tar.arg("-f");
    let status = tar
        .arg(&archive)
        .arg(&name)
        .status()
        .map_err(|error| format!("tar: {error}"))?;
    if !status.success() {
        return Err("dist: tar failed".to_string());
    }
    let bytes = std::fs::metadata(&archive).map_or(0, |meta| meta.len());
    println!(
        "dist: {} ({:.1} MB)",
        archive.display(),
        bytes as f64 / 1_000_000.0
    );
    Ok(())
}

/// A program the package holds.
#[derive(Clone, Copy)]
struct Program {
    /// Its binary's name, without `.exe`.
    binary: &'static str,
    /// Its Cargo profile (`dist` for kjk, `dist-editor` for the save editor).
    profile: &'static str,
    /// Its package, and its crate's manifest (which `cargo about` reads).
    package: &'static str,
    manifest: &'static str,
    /// Its licences' page in the package.
    licences: &'static str,
    /// On macOS: its app, the name shown, and the bundle id.
    app: &'static str,
    name: &'static str,
    id: &'static str,
    category: &'static str,
}

impl Program {
    fn file(&self) -> String {
        if cfg!(windows) {
            format!("{}.exe", self.binary)
        } else {
            self.binary.to_string()
        }
    }
}

const KJK: Program = Program {
    binary: "kjk",
    profile: "dist",
    package: "launcher",
    manifest: "crates/launcher/Cargo.toml",
    licences: "THIRD-PARTY-LICENSES.html",
    app: "kjk.app",
    name: "kjk",
    id: "io.github.kjk",
    category: "public.app-category.role-playing-games",
};

const EDITOR: Program = Program {
    binary: "kjk-save-editor",
    profile: "dist-editor",
    package: "save_editor",
    manifest: "crates/save_editor/Cargo.toml",
    licences: "THIRD-PARTY-LICENSES-save-editor.html",
    app: "kjk Save Editor.app",
    name: "kjk Save Editor",
    id: "io.github.kjk.save-editor",
    category: "public.app-category.utilities",
};

const STUDIO: Program = Program {
    binary: "kjk-studio",
    profile: "dist",
    package: "studio",
    manifest: "crates/studio/Cargo.toml",
    licences: "THIRD-PARTY-LICENSES-studio.html",
    app: "kjk Studio.app",
    name: "kjk Studio",
    id: "io.github.kjk.studio",
    category: "public.app-category.developer-tools",
};

/// The light rule data staged beside kjk Studio (`light_data`).
const LIGHT_DATA: &str = "data/lights";
/// The Modding SDK documents staged inside the kjk Studio package.
const SDK_DOCS: &str = "docs/modding-sdk";
/// The tier skill documents staged inside the kjk Studio package.
const DOCS_SKILLS: &str = "docs/skills";
/// The AI agent instruction files staged inside the kjk Studio package.
const AGENT_SKILLS: &str = "skills";
/// The skill that teaches an AI to manage the player's mods. The player
/// package has it too, because `kjk mod mcp` is part of the player's kjk.
const MOD_SKILL: &str = "skills/kjk-mods";
/// Licence file for the `line-md` marker icons embedded in `kjk-studio`.
const STUDIO_ICON_LICENSE: &str = "crates/kjk_studio/icons/LICENSE.md";
/// The fonts embedded in `kjk-studio`: the name, the copyright, and the file
/// with the text of the SIL Open Font License. Jost's file has no copyright
/// line of its own.
const STUDIO_FONTS: [(&str, &str, &str); 2] = [
    (
        "Geist and Geist Mono",
        "Copyright 2026 The Geist Project Authors (https://github.com/vercel/geist-font)",
        "crates/kjk_studio/fonts/OFL-Geist.txt",
    ),
    (
        "Jost",
        "Copyright 2019 indestructible type* (https://github.com/indestructible-type)",
        "crates/kjk_studio/fonts/OFL-Jost.txt",
    ),
];

/// Returns the archive stem for either the player package or the Studio package.
///
/// The Studio package places the version last (`kjk-studio-<os>-<arch>-<version>`),
/// so launchers up to 0.6.0 (which look for names ending in `-<os>-<arch>`) do
/// not mistake it for the player build, and Nexus uploads (which only select
/// `kjk-v*`) skip it.
pub fn package_name(studio: bool, version: &str, os: &str, arch: &str) -> String {
    if studio {
        format!("kjk-studio-{os}-{arch}-{version}")
    } else {
        format!("kjk-{version}-{os}-{arch}")
    }
}

/// Returns the complete README text shipped in a kjk Studio package.
pub fn studio_readme() -> String {
    format!("{STUDIO_README}{LEGAL_README_STUDIO}")
}

/// The text of a licence file of the repository, with Unix line ends.
fn licence_text(root: &Path, file: &str) -> Result<String, String> {
    let path = root.join(file);
    std::fs::read_to_string(&path)
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|error| format!("{}: {error}", path.display()))
}

/// The part of `NOTICE.txt` about the fonts in `kjk-studio` ([`STUDIO_FONTS`]).
fn studio_fonts_notice(root: &Path) -> Result<String, String> {
    let mut notice = "\nkjk Studio fonts\n\
                      ----------------\n\
                      These fonts are in kjk-studio (crates/kjk_studio/fonts), under the SIL\n\
                      Open Font License 1.1.\n"
        .to_string();
    for (name, copyright, file) in STUDIO_FONTS {
        let licence = licence_text(root, file)?;
        // The copyright stands above the licence once.
        let licence = licence.trim().trim_start_matches(copyright).trim_start();
        if !licence.to_uppercase().contains("SIL OPEN FONT LICENSE") {
            return Err(format!("dist: {file} is not the SIL Open Font License"));
        }
        notice += &format!("\n{name}\n{copyright}\n\n{licence}\n");
    }
    Ok(notice)
}

/// Builds `NOTICE.txt` for a kjk Studio package by combining the repository's
/// `NOTICE` with the verbatim MIT copyright and permission notice for the
/// embedded `line-md` marker icons from `crates/kjk_studio/icons/LICENSE.md`,
/// and with the licences of the embedded fonts.
pub fn studio_notice(root: &Path) -> Result<String, String> {
    let notice_path = root.join("NOTICE");
    let mut notice = std::fs::read_to_string(&notice_path)
        .map_err(|error| format!("{}: {error}", notice_path.display()))?;
    let icon_license = licence_text(root, STUDIO_ICON_LICENSE)?;
    let mit_block = icon_license
        .split_once("\n---\n")
        .map(|(_, rest)| rest.trim())
        .filter(|text| {
            text.contains("Vjacheslav Trushkin")
                && text.contains("Permission is hereby granted, free of charge")
        })
        .ok_or_else(|| {
            format!(
                "dist: {STUDIO_ICON_LICENSE} does not contain the expected line-md MIT permission \
                 notice"
            )
        })?;
    if !(notice.contains("Vjacheslav Trushkin")
        && notice.contains("Permission is hereby granted, free of charge"))
    {
        if !notice.ends_with('\n') {
            notice.push('\n');
        }
        notice.push_str(
            "\nkjk Studio icons\n\
             ----------------\n\
             The marker icons embedded in kjk-studio (crates/kjk_studio/icons) are from\n\
             line-md by Vjacheslav Trushkin (https://github.com/cyberalien/line-md),\n\
             under the MIT License (except flame.svg, which was drawn for kjk under\n\
             kjk's MIT License).\n\n",
        );
        notice.push_str(mit_block);
        notice.push('\n');
    }
    notice += &studio_fonts_notice(root)?;
    Ok(notice)
}

/// Stages all non-binary contents of the kjk Studio package into `stage`:
/// `data/lights`, `docs/modding-sdk`, `docs/skills`, `skills`, `README.txt`,
/// `LICENSE.txt`, and `NOTICE.txt` (including the `line-md` MIT notice and the
/// licences of the fonts).
pub fn stage_studio_extras(root: &Path, stage: &Path) -> Result<(), String> {
    copy_folder(&root.join(LIGHT_DATA), &stage.join(LIGHT_DATA))?;
    copy_folder(&root.join(SDK_DOCS), &stage.join(SDK_DOCS))?;
    copy_folder(&root.join(DOCS_SKILLS), &stage.join(DOCS_SKILLS))?;
    copy_folder(&root.join(AGENT_SKILLS), &stage.join(AGENT_SKILLS))?;
    write(&stage.join("README.txt"), &studio_readme())?;
    copy(&root.join("LICENSE"), &stage.join("LICENSE.txt"))?;
    write(&stage.join("NOTICE.txt"), &studio_notice(root)?)?;
    Ok(())
}

/// The sources' paths the program carries (in its panics) name no machine:
/// the home folder (cargo's registry, the toolchain) as `~`, the checkout as
/// `.`; the later, longer prefix wins where both fit.
pub fn remaps(root: &Path) -> Vec<String> {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
    home.map(PathBuf::from)
        .into_iter()
        .map(|home| (home, "~"))
        .chain([(root.to_path_buf(), ".")])
        .map(|(from, to)| format!("--remap-path-prefix={}={to}", from.display()))
        .collect()
}

/// NVIDIA's DLSS SDK (`DLSS_SDK`), what a `--dlss` package ships from.
struct Dlss {
    sdk: PathBuf,
}

impl Dlss {
    fn from_env() -> Result<Self, String> {
        if !matches!(std::env::consts::OS, "windows" | "linux")
            || std::env::consts::ARCH != "x86_64"
        {
            return Err("dist --dlss: DLSS is for Windows and Linux on x86-64".to_string());
        }
        let sdk = std::env::var_os("DLSS_SDK")
            .map(PathBuf::from)
            .ok_or("dist --dlss: DLSS_SDK names no folder (docs/BUILD.md)")?;
        if !sdk.join("include").is_dir() {
            return Err(format!(
                "dist --dlss: {} is not the DLSS SDK",
                sdk.display()
            ));
        }
        Ok(Self { sdk })
    }

    /// The signed release library (`lib/<platform>/rel/`; the `dev/` ones,
    /// with NVIDIA's debug overlay, are for development alone).
    /// Its path and file name.
    fn library(&self) -> Result<(PathBuf, String), String> {
        let (platform, name) = if cfg!(windows) {
            ("Windows_x86_64", "nvngx_dlss.dll")
        } else {
            ("Linux_x86_64", "libnvidia-ngx-dlss.so.")
        };
        let rel = self.sdk.join("lib").join(platform).join("rel");
        std::fs::read_dir(&rel)
            .map_err(|error| format!("{}: {error}", rel.display()))?
            .flatten()
            .find_map(|entry| {
                let file = entry.file_name().into_string().ok()?;
                file.starts_with(name).then(|| (entry.path(), file))
            })
            .ok_or_else(|| format!("dist --dlss: no {name}… in {}", rel.display()))
    }

    /// The library beside the program, the SDK's licence and the notices.
    fn stage(&self, stage: &Path) -> Result<(), String> {
        let (library, name) = self.library()?;
        copy(&library, &stage.join(name))?;
        copy(
            &self.sdk.join("LICENSE.txt"),
            &stage.join("NVIDIA-RTX-SDK-LICENSE.txt"),
        )?;
        let guide = self
            .sdk
            .join("doc")
            .join("DLSS_Programming_Guide_Release.pdf");
        let output = Command::new("pdftotext")
            .args(["-layout", "-enc", "UTF-8"])
            .arg(&guide)
            .arg("-")
            .output()
            .map_err(|error| {
                format!(
                    "dist --dlss: pdftotext ({error}) reads the notices out of {}; \
                     it comes with poppler (poppler-utils) or xpdf",
                    guide.display()
                )
            })?;
        if !output.status.success() {
            return Err(format!(
                "dist --dlss: pdftotext failed on {}",
                guide.display()
            ));
        }
        let notices = notices(&String::from_utf8_lossy(&output.stdout))
            .ok_or("dist --dlss: the guide has no section 9.5 Notices")?;
        write(&stage.join("NVIDIA-DLSS-NOTICES.txt"), &notices)
    }
}

/// The guide's notices, its "9.5 Notices" through the third-party software
/// up to section 9.7, without the pages' footers. The headings are told
/// from the contents' lines by those having no leader dots.
fn notices(guide: &str) -> Option<String> {
    let heading = |line: &str, number: &str| {
        let line = line.trim();
        line.starts_with(number) && !line.contains("..")
    };
    let start = guide
        .lines()
        .position(|line| heading(line, "9.5 ") && line.contains("Notices"))?;
    let mut text = String::from(
        "NVIDIA DLSS: the notices NVIDIA's DLSS programming guide asks to be shipped\n\
         with the DLSS library (section 9.5 on).\n\n",
    );
    let mut blank = false;
    for line in guide
        .lines()
        .skip(start)
        .take_while(|line| !heading(line, "9.7 "))
    {
        let line = line.trim_end();
        if line.trim_start().starts_with("NVIDIA DLSS |") && line.contains("Page |") {
            continue;
        }
        if line.trim().is_empty() {
            blank = true;
            continue;
        }
        if blank && !text.ends_with("\n\n") {
            text.push('\n');
        }
        blank = false;
        text.push_str(line);
        text.push('\n');
    }
    Some(text)
}

/// Caller-supplied rustflags (`CARGO_ENCODED_RUSTFLAGS` takes precedence over
/// `RUSTFLAGS`, matching Cargo) so CI or local linker overrides are preserved.
fn existing_rustflags() -> Vec<String> {
    if let Ok(encoded) = std::env::var("CARGO_ENCODED_RUSTFLAGS")
        && !encoded.is_empty()
    {
        return encoded.split('\u{1f}').map(String::from).collect();
    }
    if let Ok(plain) = std::env::var("RUSTFLAGS") {
        return plain.split_whitespace().map(String::from).collect();
    }
    Vec::new()
}

pub fn target_dir(root: &Path) -> PathBuf {
    std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from)
}

/// Where cargo builds a package's programs: the player's package in the
/// target folder, and the Studio package (`studio`) in `target/studio` inside
/// it. Studio's `kjk` enables `editor_tools`, so keeping it in its own target
/// folder avoids rebuilding the player's `kjk` when both packages are built
/// locally.
fn build_dir(root: &Path, studio: bool) -> PathBuf {
    let target = target_dir(root);
    if studio {
        target.join("studio")
    } else {
        target
    }
}

/// The version: the last release tag (`v…`) and the commits since (`git
/// describe`), else the commit.
fn version() -> Result<String, String> {
    let described = git(&["describe", "--tags", "--match", "v*", "--always", "--dirty"])?;
    Ok(String::from_utf8_lossy(&described).trim().to_string())
}

/// Starts `cargo about`, which writes the licences of every crate `program`
/// is built from with `features` (`about.toml`, `about.hbs`).
fn third_party_licenses(
    root: &Path,
    program: Program,
    features: &[&str],
    to: &Path,
) -> Result<std::process::Child, String> {
    Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .current_dir(root)
        .args([
            "about",
            "generate",
            "--locked",
            "--fail",
            "-c",
            "about.toml",
        ])
        .args(["-m", program.manifest])
        .args(features)
        .args(["about.hbs", "-o"])
        .arg(to)
        .spawn()
        .map_err(|error| format!("cargo about: {error}"))
}

/// `Resources/kjk.icns`, made by `iconutil` from the drawn sizes.
#[cfg(feature = "icon")]
fn app_icon(scratch: &Path, resources: &Path) -> Result<(), String> {
    let iconset = scratch.join("kjk.iconset");
    if iconset.exists() {
        std::fs::remove_dir_all(&iconset)
            .map_err(|error| format!("{}: {error}", iconset.display()))?;
    }
    crate::icon::write_iconset(&iconset)?;
    create(resources)?;
    let status = Command::new("iconutil")
        .args(["-c", "icns", "-o"])
        .arg(resources.join("kjk.icns"))
        .arg(&iconset)
        .status()
        .map_err(|error| format!("iconutil: {error}"))?;
    if !status.success() {
        return Err("dist: iconutil failed".to_string());
    }
    std::fs::remove_dir_all(&iconset).map_err(|error| format!("{}: {error}", iconset.display()))
}

#[cfg(not(feature = "icon"))]
fn app_icon(_scratch: &Path, _resources: &Path) -> Result<(), String> {
    Err("dist: built without the `icon` feature".to_string())
}

/// Seals the whole bundle with an ad-hoc signature (no identity). The
/// linker signs only the program, so the plist and icon beside it break
/// that signature, and a downloaded app with a broken one is "damaged" to
/// Gatekeeper, which no Open Anyway gets past; sealed, it is merely from
/// an unknown developer.
fn sign_ad_hoc(app: &Path) -> Result<(), String> {
    let status = Command::new("codesign")
        .args(["--force", "--sign", "-"])
        .arg(app)
        .status()
        .map_err(|error| format!("codesign: {error}"))?;
    if !status.success() {
        return Err("dist: codesign failed".to_string());
    }
    Ok(())
}

/// What macOS shows as the app's version: the tag's numbers (`v0.2.1` is
/// `0.2.1`), or 0.0.0 for a build that is not a release.
fn bundle_version(version: &str) -> &str {
    let Some(numbers) = version.strip_prefix('v') else {
        return "0.0.0";
    };
    let end = numbers
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(numbers.len());
    match &numbers[..end] {
        "" => "0.0.0",
        numbers => numbers.trim_end_matches('.'),
    }
}

fn info_plist(version: &str, program: &Program) -> String {
    let bundle = bundle_version(version);
    let Program {
        name,
        id,
        binary,
        category,
        ..
    } = program;
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundleDisplayName</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>{id}</string>
  <key>CFBundleExecutable</key><string>{binary}</string>
  <key>CFBundleIconFile</key><string>kjk</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{bundle}</string>
  <key>CFBundleVersion</key><string>{bundle}</string>
  <key>CFBundleGetInfoString</key><string>{name} {version}</string>
  <key>LSApplicationCategoryType</key><string>{category}</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#
    )
}

fn create(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|error| format!("{}: {error}", path.display()))
}

fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    create(to)?;
    let entries =
        std::fs::read_dir(from).map_err(|error| format!("{}: {error}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", from.display()))?;
        let name = entry.file_name();
        if name == ".DS_Store" {
            continue;
        }
        let kind = entry
            .file_type()
            .map_err(|error| format!("{}: {error}", entry.path().display()))?;
        if kind.is_symlink() {
            return Err(format!(
                "dist: refusing to package symbolic link {}",
                entry.path().display()
            ));
        }
        let path = entry.path();
        let target = to.join(name);
        if kind.is_dir() {
            copy_folder(&path, &target)?;
        } else {
            copy(&path, &target)?;
        }
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|error| format!("{} to {}: {error}", from.display(), to.display()))
}
