# Building

The toolchain is pinned in `rust-toolchain.toml` (Rust 1.98.1, with rustfmt
and clippy). rustup installs it on the first `cargo` call in the repo.

```bash
cargo build -p launcher      # first build compiles Bevy: ~5 min cold
cargo run -p launcher        # opens the kjk window
```

The log's first `kjk_game` line names the render backend, adapter and
driver: `render adapter backend=Vulkan adapter=… driver=…`.

## Two crates: `game` and `launcher`

- `crates/game` (package `game`, library `kjk_game`): the runtime. The
  Bevy app (window, rendering, the play view, the screens, sound and
  movies), the sim's host, and the sessions it hosts or joins. Its
  `probes` feature builds the game's own checks and the layers' probes.
- `crates/launcher` (package `launcher`, library and binary `kjk`): the
  command line, the verbs that check and measure, the playthroughs and
  chain, the probes. It builds on `game`; nothing in `game` names it.
  `launcher`'s `probes` feature (on by default) turns on `game/probes`.

Logs keep their module paths as targets: the game's read `kjk_game::…`,
the CLI's and the verbs' `kjk::…`. The default filter is Bevy's (`info`
and up, every target), so both show as before.

Once per clone, install the pre-commit hook:

```bash
cargo xtask hooks            # git config core.hooksPath .githooks
cargo xtask publish-check    # what the hook runs
```

The `Makefile` wraps the same commands (`make run`, `make publish-check`,
`make hooks`, and `make duo` for `cargo xtask duo`, `NET.md`) for machines
that have `make`.

## The commit stamp

kjk, kjk Studio and the save editor are stamped with the commit they are
built from, as `KJK_GIT_SHA`, and with the release, as `KJK_VERSION`
(`crates/launcher/stamp.rs`). The commit ends in `-dirty` when the working
tree had changes at build time. The stamp is compiled into each program's
own crate and never into the game. Each program's `main` hands the stamp to
the game when it starts (`game::stamp`). The game reads it for the network
handshake, the bug reports, the crash log, the backups of the saves and the
version line of the main menu. The save editor does not run the game. It
keeps its stamp as constants compiled into its own crate.

A program's build script runs again when the commit moves, or when a crate
that the program is built from changes. Those crates are the ones that
`Cargo.lock` lists under the program, with the patched crates in
`third_party/`. An edit to kjk Studio therefore does not rebuild kjk, and an
edit to the tests rebuilds neither. When the script runs again, cargo
compiles the program's crate again and relinks it. For kjk that takes about
4 seconds, and the game is not compiled again.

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

A new worktree's `target/` starts as a copy of the shared build seed,
before its first `cargo` command. The build seed is one build folder made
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

### Shaders read from disk

A normal build puts every shader of the game into the program. Cargo then
counts each `.wesl` file as a source of the game, so a change to a shader
rebuilds the game crate, even when `KJK_SHADER_DIR=src` already makes the
running game read its shaders from disk. The `disk-shaders` feature leaves
the shaders out of the program:

```bash
cargo build --release -p launcher --features disk-shaders
```

A `kjk` built this way reads each shader from `KJK_SHADER_DIR` when that
folder holds it, and otherwise from `crates/game/src` of the checkout it
was built from. A `KJK_SHADER_DIR` that is not a folder stops it at the
start. It also watches the files it read and compiles a changed shader
again while it runs, as `KJK_SHADER_DIR=src` does. A change to a shader
then rebuilds nothing. The commit stamp of such a build leaves the shaders
out too, so its `-dirty` mark ignores changes to them. kjk Studio takes
the same feature:
`cargo build --release -p studio --features disk-shaders`.

Use it only for look-dev work. A copy of such a binary, kept to compare
with a later build, would draw with the checkout's shaders as they are
today, not with its own. Player packages (`cargo xtask dist`) and the
default build never turn it on.

## Where the build time goes

These numbers were measured on 2026-12-14 on a MacBook Pro with an M4 Max
(16 cores), in a warm build folder, with nothing else running. Each one is
the wall time of one cargo command after a one-line change at the end of
the file named, in the release profile unless said otherwise. "Before" is
`main` at f819c35d4. "After" adds the program-only commit stamp and the
shared build of the game for the tests.

| What changed | Command | Before | After |
|---|---|---|---|
| `crates/game/src/viewer.rs` | `cargo build --release --bin kjk` | 9.5 s | 9.5 s |
| `crates/sim/src/lib.rs` | `cargo build --release --bin kjk` | 14.8 s | 14.2 s |
| `crates/launcher/src/lib.rs` | `cargo build --release --bin kjk` | 3.9 s | 3.8 s |
| A new commit with no source change | `cargo build --release --bin kjk` | 40.7 s | 3.7 s |
| The tree goes from dirty to clean | `cargo build --release --bin kjk` | 45.7 s | 3.8 s |
| `crates/studio/src/main.rs` | `cargo build --release --bin kjk` | 42.4 s | 0.3 s |
| `crates/perf_job/src/main.rs` | `cargo build --release --bin kjk` | 21.7 s | 3.7 s |
| `crates/game/src/viewer.rs`, after `cargo build --release -p launcher --bin kjk` built the same edit | `cargo test --release -p approved_tests -p launcher --no-run` | 9.6 s | 2.3 s |

The rows with `--bin kjk` were measured without `-p launcher`. With
`-p launcher`, which this section recommends below, the same edit to the
game took 9.4 seconds. Run to run, the same build varied by up to 0.3
seconds.

Before, a commit or the first edit after a clean tree changed the stamp
that was compiled into the game, and the game took 40 seconds to compile
again. An edit to kjk Studio, or to `perf-job`'s own program, ran the
game's build script and compiled the game again too. Before, the approved
tests also compiled their own copy of the game, so an edit to the game was
compiled once for `kjk` and once more for the tests.

A one-line edit to the game costs about 9.5 seconds. The game's crate
takes 6.7 seconds of it, `launcher`'s crate 2.7 seconds, and linking `kjk`
0.65 seconds.
Most of the game's 6.7 seconds does not depend on the size of the edit.
`rustc -Z time-passes` gives 2.7 seconds for writing the crate's metadata,
1.5 seconds for saving the incremental cache, 1.1 seconds for splitting the
code into units, 0.9 seconds for expanding macros and 0.9 seconds for
collecting the generic functions it uses. Type checking and code generation
are almost all reused from the build before. These costs grow with the
size of the crate. Splitting the game into smaller crates is what would
shrink them.

Things that were measured and are not worth changing:

- **A faster profile.** The same edit to the game took 9.9 seconds in the
  dev profile (our crates at `opt-level` 0, with line tables), 9.8 seconds
  without debug info and 9.1 seconds at `opt-level` 1. None of them is
  faster than the release profile in a way that matters, because code
  generation is not where the time goes. A new profile would also compile
  every dependency once more into a build folder of its own.
- **Another linker.** Apple's linker (the one in Xcode 26) links `kjk` in
  0.65 seconds. Rust's own `lld` took 1.2 seconds.
- **Bevy as a dynamic library.** With `--features bevy/dynamic_linking`, `kjk`
  linked in 0.43 seconds instead of 0.65, and the edit to the game took
  9.1 seconds instead of 9.5. Turning it on compiled the Bevy crates and
  ours again, 276 seconds here. The program it makes starts only through
  `cargo run`, or with Rust's own library folder on the library path.
- **`kjk` without `probes`.** `cargo build --release -p launcher
  --no-default-features --bin kjk` takes 6.8 seconds after the same edit to
  the game, against 9.5 seconds. `launcher`'s crate is smaller without the
  verbs that check and measure, so it takes 1 second instead of 2.7. The
  game's crate takes 6 seconds instead of 6.7. That build has none of the
  verbs that check and measure (`kjk sim`, `kjk collision`, `kjk chain` and
  the others) and no `kjk saves`, so it is for playing and viewing alone.
  `--no-default-features` also turns off `steam`, `relay` and `wasm-mods`,
  so that build cannot host or join through Steam or by room code, and it
  refuses a profile with a WASM mod.

Build `kjk` with `-p launcher`. Without it, `cargo build --release --bin kjk`
resolves the features of every crate in the workspace together, kjk
Studio's included. That build of the game differs from the one that
`-p launcher` and the approved tests share, and cargo keeps a third copy of
it.

kjk Studio still compiles the game a second time after an edit to it, about
6 seconds. Its game has none of `kjk`'s features (`probes`, `steam`,
`relay`, `wasm-mods`). Its Bevy also has the features that `bevy_egui` turns
on (`zstd` textures in `bevy_image`, the default features of `bevy_winit`,
and more of `arboard`, the clipboard's crate). `kjk` without `probes` does not share it either.

To work on kjk Studio and `kjk` at once, build them in one command:
`cargo build --release -p launcher -p studio`. Cargo then resolves their
features together and compiles the game once for both. After a one-line
edit to the game, that command took 9.7 seconds for both programs. Built
one after the other, the same edit took 9.4 seconds for `kjk`, built with
`-p launcher`, and 7.6 seconds for kjk Studio. Its game is a copy of its own, though. `-p launcher` alone and the
approved tests do not share it, so it pays off only while both programs are
being rebuilt.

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
