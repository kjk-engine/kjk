# Building

The toolchain is pinned in `rust-toolchain.toml` (Rust 1.98.1, with rustfmt
and clippy). rustup installs it on the first `cargo` call in the repo.

```bash
cargo build -p launcher                  # default build (checks, no probes; ~5 min cold)
cargo run -p launcher                    # opens the kjk window
cargo kjk-probes                         # release build with `probes` (`kjk sim probes`, `kjk gui probes`, …)
cargo probes sim probes --only "…"       # builds and runs a probe verb with `--features probes`
```

The log's first `kjk_game` line names the render backend, adapter and
driver: `render adapter backend=Vulkan adapter=… driver=…`.

## The crates of the programs

- `crates/game` (package `game`, library `kjk_game`): the game without its
  rendering hub. It holds the play view, the screens, sound and movies,
  the sim's host, the sessions it hosts or joins, the passes after the
  scene, and the plain data that the rendering reads (the scene's
  components, the lights, the settings). Its `probes` feature builds the
  game's own checks and the layers' probes.
- `crates/game_render` (package and library `game_render`): the rendering
  hub, above the game. It holds the main material and the main shader
  (`odyssey.wesl` and its modules), the spawner of KOTOR's models, the
  scene's passes, the shadows, the weather and the fog, the particles, the
  warm-up of the pipelines, and the run of the game (`runtime`). The run
  adds the game's plugins as five groups that the game exports
  (`kjk_game::app_plugins`: the engine, the extras, the play, the screens
  and the tools), each with the hub's own plugins passed in at their
  places. The order of every plugin is therefore kept in the game. Nothing in
  `game` names the hub. A view of the game that needs the hub, such as the
  wardrobe or the armory, goes through the interfaces of
  `kjk_game::model_spawn` and `kjk_game::model_fx`, which the hub answers.
- `crates/kjk` (package `kjk`, library `kjk`): the command line, the verbs
  that check and measure, the playthroughs and chain, the probes. It
  builds on `game` and `game_render`; nothing in either names it. Its default features
  enable `checks` (`kjk chain` and `kjk playthrough`, alongside
  unconditional `kjk golden`, `kjk report replay`, `kjk module` and
  `kjk play`) without compiling the layers' probe code. The opt-in
  `probes` feature (`--features probes`, or the `cargo probes` /
  `cargo kjk-probes` aliases in `.cargo/config.toml`) turns on
  `game/probes`, the layers' probes, and the remaining checking verbs
  (`kjk sim probes`, `kjk gui probes`, `kjk bench`, etc.).
- `crates/headless_verbs` (package and library `headless_verbs`): the parts
  of the command line that need neither the game nor Bevy's renderer, such
  as `kjk check` and `kjk formats`. `crates/kjk` runs them, so each command
  keeps its name. `cargo check -p headless_verbs` checks an edit here
  without compiling the game. The crate must never depend on `game`,
  `game_render` or `bevy`. A verb moves here when nothing that it uses
  needs the game.
- `crates/outln` (package and library `outln`): the macro `outln!`, which
  prints a line and exits quietly when the reader of the output is gone.
  It has no dependencies.
- `crates/sim_probes` (package and library `sim_probes`): the probes of
  `sim`. Only `kjk`, `game_action_hud` and the approved tests use it, and
  only with their `probes` feature. The examples of `session` and
  `vehicle_probes` use it too, as a dev-dependency. An edit of a probe therefore compiles
  `sim_probes`, `game_action_hud` and `kjk`, and not `sim`, `game` and the
  crates between them. For the same reason, `game` and the crates below it
  must not depend on `sim_probes`. When a check of the game needs a scene
  that a probe of `sim` stages, it takes the scene as an argument
  (`kjk_game::shot_fx::probes`). What the probes of several crates share is in
  `sim::probe` and `sim::trace`.
  A check that needs a game says "skipped" and passes when the game is not
  installed, as on CI. On a computer that has the games, use the switch
  `--need-games`. Such a check fails then, for example because of a wrong path
  in `.env`. `kjk sim probes` and the example `vehicles` of `vehicle_probes`
  have this switch.
- `crates/vehicle_probes` (package and library `vehicle_probes`): the checks of
  vehicles and space. Only `kjk` uses it, and only with the feature `probes`.
  `game`, `session` and the approved tests must not depend on it. An edit of
  one of its checks compiles 3 crates again. What these checks share with the
  checks of other crates is in `crates/vehicle_fixtures`. That crate does not
  depend on the flight models, the AI pilots or the vehicles of kjk. An edit of
  one of them therefore compiles 4 or 5 crates again, and not `game`.
  `cargo run --release -p vehicle_probes --example vehicles` builds and runs
  the checks without the game.
- `crates/kjk_studio` (package `kjk_studio`, library `kjk_studio`): kjk
  Studio, built on `game` and `game_render`.
- `crates/launcher` (package `launcher`, the program `kjk`) and
  `crates/studio` (package `studio`, the program `kjk-studio`): the two
  programs. Each is a few lines that run its library with the rendering
  systems in crates of their own (below). Each has the features of its
  library under the same names and turns the library's on, so
  `cargo build -p launcher --features probes` and
  `cargo build -p studio --features disk-shaders` work as before. The
  launcher's build script builds in the Windows icon and puts Steam's
  library beside the program.

A library and its program are separate packages because Cargo gives every
dependency of a package to every target in it. A crate that only the
program depends on would otherwise be a dependency of the library too, and
an edit in it would compile the library again. The libraries' packages are
named after their libraries, which the hot-patching tool needs.

### Rendering systems in crates of their own

A rendering system that can live apart from the hub is a crate above it,
named for the system. `crates/game_grass`, whose package and library are
both `game_grass`, holds the grass of the areas and its shader.
`crates/game_effects` holds the effects drawn over the scene and its
characters: the glow shells, the holograms, stealth, the target's glow,
the fights' and the Force's effects, the area's laid-out effects and the
dismemberment's cuts. `crates/game_space` holds the suns, planets, moons,
rings and belts in the sky of open space, and the ships that are too far
away for their models. Only the two programs depend on these crates.
Neither the game, the hub nor the programs' libraries do, so an edit in a
system compiles the system and the two programs, not the game or the hub.
A new rendering system goes in a crate of its own when it can. It goes in
the hub when the main material binds its data, as the rain's and the
fog's are, because a system crate cannot yet add a module or a binding to
the main shader. Each system crate reaches the game through one constant,
`kjk_game::systems::SystemCrate`, which its programs hand to their
libraries. [`SYSTEM-CRATES.md`](SYSTEM-CRATES.md) is the page for adding
one: the crate, each field of that constant, and what a system crate must
not do.

Logs keep their module paths as targets: the game's read `kjk_game::…`,
the CLI's and the verbs' `kjk::…`. The default filter is Bevy's (`info`
and up, every target), so both show as before.

The program `kjk` stamps the commit as `KJK_GIT_SHA` and the release tag as
`KJK_VERSION` (`crates/launcher/build.rs`, through `crates/launcher/stamp.rs`,
which every stamped program's build script reads). It hands the stamp to
its library (`kjk::run`), which passes it to `game` at startup
(`kjk_game::set_build_stamp`). The program `kjk-studio` stamps itself the
same way (`crates/studio/build.rs`) and hands its stamp to `kjk_studio::run`.
The stamp is taken in the program's package, because only that package
reaches every crate the program is built from, the rendering systems in
crates of their own among them. The libraries have no build script, so a
commit does not compile them again. The save editor stamps itself too and
reads the stamp in its own crate. `game/build.rs` does not watch git state
or sibling crates, so editing unrelated crates or making a commit never
rebuilds `game`.

A program's build script runs again when the commit moves, or when a crate
that the program is built from changes. Those crates are the ones that
`Cargo.lock` lists under the program, with the patched crates in
`third_party/`. Some crates build in files from outside their folders, such
as the rulebook in `data/rules` and the lights in `data/lights`. A table in
`stamp.rs` lists those files, and they are watched too. So are the files
every program is built with: `Cargo.lock`, the workspace's `Cargo.toml`,
`rust-toolchain.toml`, `.cargo/config.toml` and `stamp.rs` itself. The
commit ends in `-dirty` when a file under one of these watched paths has
changes that are not committed. Only files that git already tracks count,
so a new file that was never added does not. A change anywhere else, such
as in another program, the tests or the docs, neither reruns the script nor
marks the program `-dirty`.

Once per clone, install the git hooks:

```bash
cargo xtask hooks            # git config core.hooksPath .githooks
cargo xtask publish-check    # what the pre-commit hook runs
cargo fmt --all -- --check   # what the pre-push hook runs
```

The setting is a relative path, so every worktree uses the hooks of its own
branch.

The `Makefile` wraps the same commands (`make run`, `make publish-check`,
`make hooks`, and `make duo` for `cargo xtask duo`, `NET.md`) for machines
that have `make`.

## Rebuild times

Our crates build incrementally in release too (`[profile.release]` in
`Cargo.toml`; cargo never does so for dependencies, which stay at
`opt-level` 3 and rebuild only when they change). Measured 2026-10-11 on
the 12-core Mac: a one-line change in `sim` to a new `kjk` took 137 s,
123 s of it the `launcher` crate, and takes 12 s so; one in `launcher`
15 s. The sim runs no slower (a playthrough's CPU time the same within
1%) and its hash is unchanged. CI sets `CARGO_INCREMENTAL=0`: it builds
once.

The `ui` crate builds at `opt-level` 1 in the dev profile
(`[profile.dev.package.ui]` in `Cargo.toml`). The screens' pictures drawn
on the CPU (`kjk gui story`, the probes, the catalogue's control trees)
spend most of their time in its rasteriser. Measured 2026-11-28 on a busy
Mac, one story of the modern character designer took 6.9 s at `opt-level`
0 and 1.8 s at 1, and its pictures were the same to the byte. A rebuild
after a change to `ui` took 9 s, no longer than before.

Splitting the game out of `launcher` (2026-10-16, same Mac, warm target,
`cargo build --release -p launcher`, a constant added to the file): a
change to a verb (`chain.rs`) went from 18 s to 3.5 s, `cargo clippy -p
launcher --all-targets` from 4.7 s to 2.1 s; a change to the game
(`scene.rs`) from 36 s to 28 s, clippy 7.3 s either way (the game is
still one crate, which the verbs then build on).

Measured on 2026-12-13 on the 12-core Mac at commit `11f866516`, from a
warm seeded `target/` with `cargo build --release --timings -p launcher
--bin kjk`. Each run changed one string literal inside a function body and
reverted it afterwards.

- **One-line change in `sim` (`crates/sim/src/rate.rs`), default features
  (load average 5.10 25.22 24.13):** 54.20 s total. Cargo rebuilt `sim`
  (16.56 s), `game` build script (0.38 s), `launcher` build script (0.60 s),
  `commands` (0.31 s), `saves` (0.91 s), `session` (1.15 s), `net` (1.14 s),
  `game` (35.30 s), `launcher` library (33.78 s), and the `kjk` binary
  (2.83 s). Because Cargo pipelines metadata, `game` started at 7.35 s and
  `launcher` started at 17.57 s, so the critical path ran through `sim`,
  `session`, `net`, `game`, `launcher`, and the `kjk` binary.
- **Same change in `sim`, built with `--no-default-features --features
  steam,wasm-mods` to leave out the probes (load average 4.97 17.16
  21.08):** 40.88 s total. Leaving out `probes` cut `sim` from 16.56 s to
  4.39 s and the `launcher` library from 33.78 s to 5.70 s. The other
  rebuilt crates were `game` build script (0.59 s), `launcher` build script
  (0.41 s), `commands` (0.32 s), `saves` (0.66 s), `session` (1.02 s),
  `net` (0.67 s), `game` (33.22 s), and the `kjk` binary (2.54 s).
- **One-line change in `studio` (`crates/studio/src/main.rs`), default
  features (load average 5.62 13.47 18.42):** 36.81 s total. Neither `game`
  nor `launcher` depends on `studio`, but `crates/game/build.rs` watches
  `crates/studio` and reran in 0.35 s, which rebuilt `game` (32.87 s),
  the `launcher` library (4.88 s), and the `kjk` binary (2.67 s).

Measured on 2026-12-14 on Google Colab (12-core NVIDIA L4 GPU VM, mold linker)
at `8d512500a` after moving the commit stamp into `launcher` and splitting
`checks` (default) from `probes` (opt-in):

- **Baseline (`probes` default, before moving the commit stamp):** a one-line
  edit in `studio` took 23.05 s (`game` 17.73 s, `launcher` lib 7.03 s,
  `kjk` bin 1.14 s); a one-line edit in `sim` took 37.18 s (`sim` 10.49 s,
  `game` 20.04 s, `launcher` lib 8.10 s, `kjk` bin 1.16 s).
- **After moving the commit stamp, with `probes` still on:** `studio` edit
  dropped to 0.65 s (0 crates rebuilt); `sim` edit stayed 37.30 s (`sim`
  10.77 s, `game` 20.39 s, `launcher` lib 7.89 s, `kjk` bin 1.10 s).
- **After splitting `checks` (default) from `probes` (opt-in):** `studio` edit
  took 0.63 s (0 crates rebuilt); `sim` edit dropped to 26.32 s (`sim`
  6.07 s, `game` 17.55 s, `launcher` lib 2.76 s, `kjk` bin 1.11 s), within
  0.07 s of `--no-default-features --features steam,wasm-mods` (26.25 s) while
  keeping `kjk chain`, `kjk playthrough`, `kjk golden`, `kjk report replay`,
  `kjk module`, and `kjk play` in the default binary.

`cargo kjk-probes` and `cargo test --release -p approved_tests --features
rig` build the game with the same features, so the tests reuse the game
that `cargo kjk-probes` built. For that, the game's `probes` feature also
turns on the probes of the layers that only the approved tests run
(`audio`, `bink` through `movie`, `loose`, `mod_manager` and `vfs`), and
`combat_builtin/probes` turns on `combat_rtwp/mock-host`. When you add a
library to `approved_tests`, turn on only the features that the test needs.
One feature that `cargo kjk-probes` does not have makes the tests compile a
second game. `xtask` writes the
Windows icon file itself, so the tests' build does not turn on the `image`
crate's `ico` and `bmp` formats. `embed-resource`, which builds that icon into
`kjk.exe`, is a dependency on Windows only. It turns on features of `memchr` and
`toml_datetime` that the tests build without, so on Windows the tests still
compile the game a second time. The plain `cargo test --release -p
approved_tests` does not build the game at all.

There are two ways to make the first build in a new worktree fast. Use one
of them and not both, because the cache cannot use crates that were compiled
against the seed's copies of the dependencies.

- **A compiler cache.** With `kache` as cargo's `rustc-wrapper`, the first
  build in a new worktree took 20 and 43 seconds on an M-series MacBook with
  other builds running (2026-12-22). The cache also stores our own crates and
  the crates that `cargo clippy` checked. The next section names the one rule
  that our crates must follow for this.
- **The build seed**, on a machine without a compiler cache.

With the seed, a new worktree's `target/` starts as a copy of the shared build
seed, before its first `cargo` command. The build seed is one build folder made
from `origin/main`, kept in `~/Library/Caches/kjk-seed/target`. On macOS
the copy is a clone (APFS copy-on-write). It takes about a second and no
disk. Cargo then rebuilds our crates alone (80 s), never Bevy and the
other dependencies (~20 minutes cold). The dependencies are on disk once,
in the seed, however many worktrees there are. From the new worktree, on
macOS:

```bash
cp -c -R ~/Library/Caches/kjk-seed/target target
```

To build the seed, run this from a checkout of `origin/main`:

```bash
CARGO_TARGET_DIR=~/Library/Caches/kjk-seed/target cargo build --release -p launcher --bin kjk
```

Build it again when `Cargo.lock` or `rust-toolchain.toml` on `origin/main`
change. Delete the seed's `release/incremental` and `debug/incremental`
folders afterwards. Incremental state is tied to the folder it was built
in, so a clone never reuses it, and it is most of a build folder's size.

Worktrees keep their own `target/`: one shared by all (`CARGO_TARGET_DIR`)
makes parallel builds wait on its lock and rebuilds our crates at every
switch of branch.

### Compiled crates that worktrees use together

A compiler cache such as `kache` or `sccache` can take a crate that one
worktree compiled and use it in another worktree. This works only when the
crate does not read the path of its checkout while it compiles. When it
does, the crate and every crate that depends on it are compiled again in
each worktree.

So a library crate must not use `env!("CARGO_MANIFEST_DIR")` anywhere:

- To find a file of the checkout while the program runs, use
  `ui::catalogue::root()`.
- To build a file's text into the program, write its path from the source
  file that names it, `include_str!("grass.wgsl")`. The compiler tells the
  cache every variable that the crate reads, so
  `include_str!(concat!(env!("CARGO_MANIFEST_DIR"), ...))` also ties the
  crate to its checkout, even though only the text is built in.
- A build script that writes Rust source writes the text of a data file
  into it, and not the file's path.

Programs, build scripts and tests may build in the path, because no other
crate depends on them.

### A build for look work

While you work on the look of the game, build with these two aliases:

```bash
cargo kjk-dev       # target/dev/release/kjk
cargo studio-dev    # target/dev/release/kjk-studio
```

Both turn on the `disk-shaders` feature (below), and both build our own
crates without rustc's local ThinLTO. In the release profile, rustc runs
ThinLTO over all of a crate's code generation units after every edit,
however small the edit. For the game, that is most of what a one-line
change costs. The aliases run `crates/dev_build`, which builds with
`-C lto=off` for our own crates only. The outside crates and `third_party/`
keep their release flags, so the compile cache shares them with the release
build. The code is the release code except for inlining between a crate's
code generation units, so it runs slower by an amount nobody has measured.

`dev_build` adds the flag as cargo's `RUSTC_WRAPPER` and then calls the
wrapper that was set before, such as `kache`. It is not a workspace wrapper,
because `kache` stores nothing that is built through one. It is not a cargo
profile either, because cargo accepts `lto` only for a whole profile, and
the outside crates would then compile a second time.

Cargo builds into `target/fast/release/`. `dev_build` then copies the
finished program to `target/dev/release/`, so a release build never picks up
a crate built without ThinLTO.

On macOS, each of the two programs also carries an Info.plist with a
bundle identifier of its own: `io.github.kjk.dev` for `kjk` and
`io.github.kjk.dev.studio` for kjk Studio. The linker writes it into the
program (`-sectcreate __TEXT __info_plist`), so the program needs no app
bundle around it. Metal then keeps the program's compiled shaders in a
folder of their own, such as
`$(getconf DARWIN_USER_CACHE_DIR)io.github.kjk.dev.studio`. A program
without a bundle identifier shares Metal's one cache folder with every
other such program on the Mac, and that folder misses often. On 402dxn,
kjk Studio's 147 pipelines took 1.5 s at a warm start with a folder of
its own, and from 1.5 to 15.8 s on the shared folder. The first start
after a shader change still compiles everything once.

#### The first launch of a new program

macOS checks every program the first time it runs it. The check is made
once per file, not once per boot, and every link makes a new file. So
every build of kjk Studio or `kjk` pays it at its next start. The system's
log shows three parts. First, syspolicyd looks for a notarization ticket
online. Second, it validates the program's signature over the whole file.
Third, XProtect scans the whole file with its malware rules. A second
launch of the same file skips all three.

The linker signs each program with an ad hoc signature of its own. That
signature takes the slow path of the validation. On macOS, `cargo kjk-dev`
and `cargo studio-dev` therefore sign each program again with `codesign`
right after its link, which makes its first launch about a third shorter.
A program that codesign cannot sign keeps the linker's signature and
still runs, and the build says so with a warning.

`KJK_DEV_STRIP_SYMBOLS=1` also leaves the programs' local symbols out
(`-Wl,-x`). The programs are then about 40% smaller, and their first
launch takes about half as long as with the linker's signature, because
both the validation and the scan go over the whole file. The cost is that
a panic's backtrace then shows no function names, because these builds
carry no debug information and the symbols are the only source of the
names. So it is off by default. Turn it on for a loop that restarts the
program many times and does not read backtraces. A change of the setting
links both programs again.

The XProtect scan remains in every case. Only a system setting removes
it, and the project does not ask anyone to change one. These builds never
reach players: `cargo xtask dist` and the plain release build are not
signed again or stripped this way.

#### The first launch of a new program

macOS checks every program the first time it runs it. The check is made
once per file, not once per boot, and every link makes a new file. So
every build of kjk Studio or `kjk` pays it at its next start. The system's
log shows three parts. First, syspolicyd looks for a notarization ticket
online. Second, it validates the program's signature over the whole file.
Third, XProtect scans the whole file with its malware rules. A second
launch of the same file skips all three.

The linker signs each program with an ad hoc signature of its own. On
macOS, `cargo kjk-dev` and `cargo studio-dev` sign each program again with
`codesign` right after its link. In our measurements, a program signed
again this way passed the first launch's check faster than one that kept
the linker's signature. A program that codesign cannot sign keeps the
linker's signature and still runs, and the build says so with a warning.

`KJK_DEV_STRIP_SYMBOLS=1` also leaves the programs' local symbols out
(`-Wl,-x`). The programs are then smaller, and in our measurements their
first launch was shorter still. The cost is that a panic's backtrace then
shows no function names, because these builds carry no debug information
and the symbols are the only source of the names. So it is off by default.
Turn it on for a loop that restarts the program many times and does not
read backtraces. A change of the setting links the program being built
again. The other program keeps the choice of its own last link until it is
built. Two builds of one program at once in one worktree with different
settings are not supported. On Linux and Windows the development build
neither signs nor strips the programs, so the setting does nothing there.

The XProtect scan remains in every case. Only a system setting removes
it, and the project does not ask anyone to change one. These builds never
reach players: `cargo xtask dist` and the plain release build are not
signed again or stripped this way.

Use the plain release build (`cargo build --release ...`) for every
measurement, for pictures that go into a pull request, and for anything
compared with an earlier build.

### Shaders read from disk

A normal build puts every shader of the game into the program. Cargo then
counts each `.wesl` file as a source of its crate, so a change to a shader
rebuilds that crate, even when `KJK_SHADER_DIR=src` already makes the
running game read its shaders from disk. The `disk-shaders` feature leaves
the shaders out of the program:

```bash
cargo build --release -p launcher --features disk-shaders
```

A `kjk` built this way reads each shader from `KJK_SHADER_DIR` when that
folder holds it, and otherwise from its crate's source folder in the
checkout it was built from: `crates/game/src` for the game's own shaders,
`crates/game_render/src` for the main shader and the hub's, and a system
crate's `src` for that system's. A `KJK_SHADER_DIR` that is not a folder stops it at the
start. It also watches the files it read and compiles a changed shader
again while it runs, as `KJK_SHADER_DIR=src` does. A change to a shader
then rebuilds nothing. One shader is the exception: frame generation hands
`frame_gen/fg_present_compose.wgsl` to wgpu itself, so a change to it
takes effect only when kjk starts again. The commit stamp of such a build leaves the shaders
out too, so its `-dirty` mark ignores changes to them. kjk Studio takes
the same feature:
`cargo build --release -p studio --features disk-shaders`.

Use it only for look-dev work. A copy of such a binary, kept to compare
with a later build, would draw with the checkout's shaders as they are
today, not with its own. Player packages (`cargo xtask dist`) and the
default build never turn it on.

## Windows

Build with the MSVC toolchain. It needs Visual Studio Build Tools with the
"Desktop development with C++" workload (the linker and Windows SDK).

The GNU toolchain does not build this repo without MinGW (`dlltool.exe`).
rustup resolves a pinned version for its *default host*, so if
`rustup show` says `Default host: x86_64-pc-windows-gnu`:

```bash
rustup set default-host x86_64-pc-windows-msvc
```

On Windows, wgpu picks Vulkan when the driver offers it, DX12 otherwise.
A build with DLSS (below) makes its renderer through Vulkan alone, and
falls back to wgpu's own choice when no Vulkan instance can be made.

## Linux and macOS

Linux needs `pkg-config libwayland-dev libxkbcommon-dev libasound2-dev
libudev-dev` (what CI installs; udev for gamepads).
macOS needs nothing extra. Game paths go in `.env` (from `.env.example`).

The macOS Steam ports keep their data inside the `.app` bundle
(`Contents/Assets` for KOTOR, `Contents/GameData` for TSL, `Contents/base`
for Jedi Academy). Discovery looks there, so a variable may name the Steam
folder or the `.app` itself.

## DLSS

The `dlss` feature (`cargo build -p launcher --features dlss`) adds DLAA
and DLSS to the anti-aliasing choices (`crates/game/src/temporal.rs`),
through Bevy's `dlss` and the `dlss_wgpu` crate. It is for Windows and
Linux on x86-64, an NVIDIA RTX card and the Vulkan backend; on macOS the
feature builds nothing, so `--all-features` builds there as before. The
release packages are built without it until NVIDIA has approved the use
of its marks (`RELEASE.md`).

Building it needs, besides the toolchain:

- **NVIDIA's DLSS SDK** at the tag `dlss_wgpu` pairs with: **v310.9.1**
  for `dlss_wgpu` 6.0.1 (Bevy 0.20, wgpu 30; the crate's readme has the
  chart, `Cargo.lock` the version). Read its licence first
  (`LICENSE.txt`, the NVIDIA RTX SDKs licence), then
  `git clone --depth 1 --branch v310.9.1 https://github.com/NVIDIA/DLSS.git`
  and set `DLSS_SDK` to that folder's absolute path. The build links its
  static NGX library (`lib/<platform>/`); a run finds the DLSS library in
  `$DLSS_SDK/lib/<platform>/rel/` while `DLSS_SDK` is set, or beside the
  program.
- **The Vulkan headers**, in `$VULKAN_SDK/include/vulkan` (`Include` on
  Windows): the [Vulkan SDK](https://vulkan.lunarg.com/sdk/home) sets
  `VULKAN_SDK` itself; a clone of
  [Vulkan-Headers](https://github.com/KhronosGroup/Vulkan-Headers) does
  as well, which is what CI uses (v1.4.335), and on Linux the distribution's
  headers too (`libvulkan-dev`, `VULKAN_SDK=/usr`).
- **clang**, for the bindings (bindgen): `libclang-dev` on Linux, LLVM on
  Windows (`LIBCLANG_PATH` naming its `bin` folder if it is not found).

```bash
export DLSS_SDK=/abs/path/to/DLSS VULKAN_SDK=/abs/path/to/Vulkan-Headers
cargo run -p launcher --features dlss
```

The log says whether the card offers DLSS (Bevy's "DLSS is not supported
on this system" when not); `KJK_AA=dlss_quality` (or `dlaa`,
`dlss_balanced`, `dlss_performance`, `dlss_ultra_performance`) picks it for
a run. Without the card the choices are hidden and a saved one plays as
TAA. The SDK's `dev/` libraries (NVIDIA's on-screen debug overlay) are
for development alone and never ship.

Bevy's `force_disable_dlss` (`dlss_wgpu`'s mock) builds without the SDK
but leaves Bevy's DLSS module out, so it type-checks none of kjk's DLSS
code: that needs the SDK, on Linux or Windows. On a Mac, a Linux container
does (`rust:bookworm` with `libclang-dev` and the packages above,
`DLSS_SDK` and `VULKAN_SDK` mounted in, `cargo clippy -p launcher
--features dlss`); it checks, it does not link (the NGX library is
x86-64).

## CI

`ci.yml` runs on pushes to main and on pull requests (not when only `docs/`
or `*.md` files change): Linux only, two jobs side by side (tests:
publish-check, licences (`cargo deny`), fmt, the approved tests; clippy: both lints), and on main,
beside them, `kjk` built and started with `--help`, and again with DLSS
(`--no-default-features --features dlss`, as the releases build it). Only main saves the
build caches. clippy's `--all-features` takes in `dlss`, so it checks out
NVIDIA's SDK and the Vulkan headers (`.github/actions/dlss-sdk`: the files
a build uses, cached by their tags).
Windows/macOS builds and the screenshot runs are `manual.yml`: Actions →
manual → Run workflow, with a checkbox for each. It also runs on the 1st of each month
with the approved tests alone on Windows and macOS (the sim's hash).
