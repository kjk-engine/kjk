# WASM mods (`wasm_host`, `mod_abi`)

A WASM mod is a WebAssembly module that offers one or more of the five
hooks of `sim_core::hooks` (`docs/SIM.md`, section "Hooks"). The base game
stays native Rust. WebAssembly is only for mods. The crate `wasm_host`
loads and runs such a module in Wasmtime, and its adapters put the module's
hooks into a `HookList` beside native hooks.

A mod declares its module in the `[wasm]` section of its `mod.toml`, and
the game loads the module when it loads the mod profile (section "Mods in
a profile" below). The game reaches `wasm_host` only through its cargo
feature `wasm-mods`. The launcher `kjk` turns it on by default, and so do
the release builds (`cargo xtask dist`). Without the feature, Wasmtime is
not part of the game's build, and the game refuses a profile with a WASM
mod.

## The crates

- `mod_abi` contains the flat `#[repr(C)]` values the hooks take and fill in,
  their bounds such as `MOST_EFFECT_CMDS`, and the names and sizes of the
  WASM interface (`mod_abi::wasm`). It has no dependencies and builds
  without `std`, so a mod depends on it and on nothing else of kjk.
  `sim_core::hooks` re-exports all of it, so `sim::hooks::DamageCtx` is
  `mod_abi::DamageCtx`.
- `wasm_host` depends on `mod_abi`, `sim_core` (for the hook traits),
  `collision` (for the trig functions), `store` (for the compiled-module
  cache), `blake3`, `wasmtime` and `wasmparser`. It does not depend on
  `sim`, and `sim` does not depend on it.

The approved test `phase2a3_mod_abi_layout` pins the size, the alignment
and every field offset of each value type. Every field is an integer or a
float of fixed size, so a struct has the same layout on `wasm32` as on a
64-bit host. A change to a pinned number breaks every built mod.

## Wasmtime

The workspace pins Wasmtime 51.0.1 exactly, with the cargo features
`cranelift` and `runtime` and nothing else. There is no component model, no
WASI, no pooling allocator and no cache of Wasmtime's own. `wasmparser` is
pinned to 0.263.0, the version Wasmtime 51 reads modules with.

A newer Wasmtime may compile or count fuel differently. After an update,
the three-system workflow (below) must pass again with equal digests, and
`wasm_host::WASMTIME_VERSION` must name the new version, because the cache
key uses it. The approved test checks that constant against `Cargo.lock`.

The engine (`Host::with_cache`) is configured like this:
- Fuel is on.
- NaN canonicalization is on. A float operation that makes a NaN makes the
  bits `0x7FC00000` on every processor. Without it, an x86 processor makes
  `0xFFC00000` for 0 divided by 0, and an ARM processor makes `0x7FC00000`.
- Every WebAssembly feature outside `wasm_host::FEATURES` is off.
  `FEATURES` is WebAssembly 2.0 without SIMD.
- `memory_init_cow` is off, so a memory is filled by copying.
- Cranelift compiles every module.

## What a mod's module must be

`wasm_host::validate` checks a module's bytes and refuses it, with
`ModFault::Invalid`, when any of these is true:
- It is not valid WebAssembly with the features of `FEATURES`. Threads,
  atomics, shared memory, relaxed SIMD, SIMD, 64-bit memory, several
  memories, exceptions and garbage-collected types are therefore refused.
- It imports anything other than the three trig functions below, or imports
  one of them with another type. A module that imports a clock, a random
  number, WASI or a memory is refused.
- It has a mutable global that it does not export, or a table that it does
  not export. The host could not reset either between calls.
- It does not have exactly one memory, exported as `memory`, that is not
  shared, is 32-bit, and declares a maximum of at most 256 pages (16 MiB).
- It does not export `init_post_load: [] -> []` and
  `io_buffer: [] -> [i32]`.
- It exports a hook function with a type other than
  `[i32, i32, i32, i32] -> [i32]`.

A Rust mod meets these rules with these link options for
`wasm32-unknown-unknown`, which `crates/wasm_host/guests/.cargo/config.toml`
has:
- `-C link-arg=-zstack-size=32768` makes a stack of 32 KiB. The memory the
  host copies before each call is then 64 KiB for a small mod.
- `-C link-arg=--export=__stack_pointer` exports the stack pointer, a
  mutable global.
- `-C link-arg=--export-table` exports the function table.
- `-C link-arg=--max-memory=16777216` declares the maximum of 16 MiB.

A mod should build with `panic = "abort"` and `#![no_std]`, and define a
panic handler that runs `core::arch::wasm32::unreachable()`. It should also
build with `strip = true`. Without it, the module keeps a name section with
mangled symbol names, and those names contain a hash of the crate's folder.
The same source built in two folders then makes two different modules.

## The interface

The names are constants in `mod_abi::wasm`.

| Export | C signature | What it does |
|---|---|---|
| `memory` | | The module's memory. |
| `init_post_load` | `void init_post_load(void)` | Runs once after loading, with 100,000,000 units of fuel. The init numbers are in the I/O buffer while it runs (section "Init numbers"). The host saves the module's image after it. |
| `io_buffer` | `uint8_t *io_buffer(void)` | Returns the address of the I/O buffer: 4,096 bytes (`IO_BYTES`), at an address that is a multiple of 8. `mod_abi::export_io_buffer!()` defines it. |
| `kjk_on_damage` | `int32_t kjk_on_damage(const uint8_t *input, uint32_t input_len, uint8_t *output, uint32_t output_len)` | The input is a `DamageCtx` (24 bytes) followed by the target's running effects as `LastingView`s (32 bytes each, at most 126). The output is a `DamageMod` (16 bytes). |
| `kjk_tick` | the same | The input is `dt_ms` as a `uint32_t`. The output is the slot's `LastingView` followed by a `StatDelta` (40 bytes). |
| `kjk_apply` | the same | The input is a `CastCtx` (96 bytes). The output is an `EffectCmds` (164 bytes). |
| `kjk_score` | the same | The input is an `AiView` (536 bytes). The output is a `TacticBids` (68 bytes). |
| `kjk_eval_move` | the same | The input is a `MoveActor` (8 bytes). The output is a `MoveMod` (12 bytes). |

For each call, the host writes the input at the start of the I/O buffer and
the output at the first multiple of 8 bytes after the input
(`mod_abi::wasm::output_offset`). The output contains the value as it is
before the call, for example the `DamageMod` that earlier hooks of the same
hit filled in. The function changes the output in place and returns 0. The
host writes every field of a value little-endian at its offset, and writes
0 into every padding byte, so a guest that reads a padding byte reads 0 on
every peer.

A mod may import these functions from the module `kjk`. Each is one of
`collision::trig`'s functions, which return the same bits on every system.
`mod_abi::wasm::host` has safe wrappers for a Rust mod.

| Import | C signature | Result |
|---|---|---|
| `sin_cos_deg` | `uint64_t sin_cos_deg(float degrees)` | The sine's bits in the low 32 bits and the cosine's bits in the high 32 bits. |
| `sin_cos` | `uint64_t sin_cos(float radians)` | The same for an angle in radians. |
| `atan2_deg` | `float atan2_deg(float y, float x)` | The angle of the vector (x, y) in degrees. |

## Init numbers

Before the host runs `init_post_load`, it writes the mod's init numbers at
the start of the I/O buffer. The first 4 bytes are the count as a
little-endian `uint32_t`, and the next 4 bytes are 0. The numbers follow
from offset 8 (`INIT_NUMBERS_AT`), each a little-endian `double`. There
are at most 64 (`MOST_INIT_NUMBERS`).

The numbers are the ones the mod's `[wasm]` section asks for. First come
the mod's own rule numbers that `rules` names, in that order, as the rule
book has them after every rule file of the profile is read
(`mods.<mod id>.<name>`). Then come the row numbers of the labels that
`rows` names, in that order, each in the merged table after every mod's
rows are added. A rule or a label that is not there is NaN, and
`kjk mod check` fails on it, so a typo in `rules` or `rows` does not reach a
player.

The first hook call overwrites the buffer, so a mod copies the numbers it
needs into its own statics in `init_post_load`. The host saves the image
after `init_post_load`, so the statics keep these values in every call.
`mod_abi::export_io_buffer!()` also defines `kjk_init_numbers()`, which
reads them. Rust mods use `mod_abi::wasm::init_numbers` through it.

## Loading and calling

`Guest::load_with(&host, &validated, &numbers)` compiles the module,
instantiates it, asks `io_buffer` for the buffer's address, writes the init
numbers `numbers` at the start of the buffer, runs `init_post_load`, and
saves the image. `Guest::load(&host, &validated)` does the same with no
numbers. The image is the whole memory, the value of every exported mutable
global, and every slot of every exported table, in the order of the export
names.

`Guest::call(export, input, output)` puts the image back, writes the input
and the output, sets the fuel to `CALL_FUEL`, and calls the export. When the
export returns 0, `output` becomes what the guest left there. When a call
grew the memory or a table, the next call makes a new instance and runs
`init_post_load` again instead of copying the image. That makes the same
image, because `init_post_load` sees nothing but the module.

A guest therefore keeps no state between calls. A counter in a `static`
reads on every call the value that `init_post_load` left. The approved test
shows this with the guest `counter`, and with a module built in the test
that changes a mutable global and a table slot on every call.

One call of the doubling guest's damage hook, with the reset of its 64 KiB
image, took between 0.65 and 1.15 microseconds on an Apple M-series Mac
(release build, 20,000 calls).

## Fuel

`CALL_FUEL` is 1,000,000 units for every call, on every peer. Wasmtime 51
spends one unit for each WebAssembly instruction, except `nop`, `drop`,
`block`, `loop`, `unreachable`, `return`, `else` and `end`, which cost
nothing. The largest call of the test guests uses 1,287 units. A guest that
loops forever stops after about 45 microseconds on an Apple M-series Mac.
Because the count is in WebAssembly instructions, a call that runs out of
fuel runs out at the same instruction on every peer.

## Faults

`ModFault` has four variants, and each names the mod's ID:
- `Invalid`: the module was refused by `validate` or could not be loaded.
- `Trap`: the call trapped, for example on an out-of-bounds access.
- `FuelExhausted`: the call used all of its fuel.
- `BadOutput`: the export returned a status other than 0, or wrote an
  `EffectCmds` or a `TacticBids` with a length above its limit of 8.

A fault during a call discards the call's output. The hook's output keeps
the value it had before the call, and the sim continues as if the hook had
not run. The adapter's `GuestHandle` counts the faults, keeps the last one,
and prints the first one to standard error with the mod's ID.

A guest that recurses very deeply can overflow Wasmtime's native stack,
which is 512 KiB. The depth at which this happens depends on the processor,
so such a guest could trap on one system and not on another. The fuel
limit does not prevent this. A mod must not recurse deeply.

## The adapters

`WasmDamageHook`, `WasmStatusEffect`, `WasmPowerEffect`, `WasmAiTactic` and
`WasmSaberMove` each keep a `GuestHandle` and implement one hook trait with
one `Guest::call`. `new(&handle)` refuses a guest that does not export the
hook's function. Several adapters of one module use one handle.

The hook traits take `&self`, so a handle keeps its `Guest` behind a
`Mutex`. The sim calls hooks from one thread, so the lock is never waited
for.

## Mods in a profile

A mod that has code declares it in its `mod.toml`:

```toml
[capabilities]
wasm = true

[wasm]
module = "sith_bleed.wasm"
rules = ["saber_bonus"]
rows = ["spells.SITH_BLEED"]

[wasm.hooks]
kjk_on_damage = 0
```

- `module` is the module's file, a `.wasm` file inside the mod's folder.
- `[wasm.hooks]` lists each hook function the module offers, with its
  priority. A hook with a lower priority runs first. The section must list
  at least one function, and only the five names of the table above.
- `rules` and `rows` name the init numbers (section "Init numbers").
  Together they may name at most 64.

`capabilities.wasm = true` and the `[wasm]` section go together. A manifest
with only one of them is refused.

When the game opens an install with a mod profile
(`kjk_game::installs::Install`), it reads each WASM mod's module
(`kjk_game::mod_hooks::wasm_mods`, with `record::read_wasm_module`). The
module's path, after links are followed, must be inside the mod's folder,
and the file may be at most 8 MiB (`record::MOST_WASM_BYTES`). The game
checks the size before it reads more than that. The manifest refuses a
module path with a `\` or a `:` (a drive letter) on every system. The first
level the install plans loads the modules (`mod_hooks::hooks_of`): it
validates each one, checks that it exports every hook function its section
lists, and loads it with its init numbers. The result, a `ProfileMods`,
implements `sim::hooks::ModHooks`, and `Installer::prepare_with` puts it on
every level it plans (`sim::Level::with_mods`). A load that fails is not
kept, so the next level the install plans tries again.

The game keeps each opened install for the rest of the process. The key of
an install opened with a profile has the profile's text, the profile's rule
book, and a stamp of the path, size and modification time of every file in
the profile's folders and its mods' folders (`vfs::profile::folders_stamp`).
When a mod's module is rebuilt in place, the stamp changes, so the next open
reads the mod again and serves the new module.

`SimWorld::from_snapshot_with_rules` gives a world built in such a level
the hooks of the level's mods. Every world of a level is built through it:
a new game, a loaded save, a level change, a co-op host's world and a
co-op client's world, and every replay (`Recording::play` and its variants,
and `kjk sim replay`). A level without mods gives a world no hooks, as
before.

`SimWorld::restore_from` changes a world's hooks exactly when the level's
mods change. When the new level was built with other mods than the world's
level (`Level::same_mods`, which compares the loaded profile, not only its
digest), the world takes the new level's hooks, or no hooks when the new
level has no mods. When both levels have the same mods, or both have none,
the world keeps its hooks, also hooks set with `SimWorld::set_hooks`.

A replay plays by the rule book of the profile its levels were built with
(`Recording::play_checked` takes it, and `kjk sim replay --profile` passes
the profile's). A module change (`SimWorld::install`) keeps the world's rule
book.

Each hook's key (`HookKey`) is the priority its `[wasm.hooks]` entry
names, the mod's position in the profile's load order as `mod_index`, and
`entry` 0. A mod's lightsaber styles (`styles/*.toml`) use the same
`mod_index`, so the hooks of two mods run in the order the profile loads
them.

### What peers and replays compare

- The profile's digest (`ProfileMount::content_digest`) hashes every file
  in each mod's folder, so it includes each module's bytes. Co-op peers
  compare it as the world group `profile`.
- The WASM modules of all the profile's mods are also one world group,
  `wasm`. Its digest hashes each WASM mod's ID and the BLAKE3 hash of its
  module's bytes, in load order. When two peers have different builds of a
  mod, the refusal says "The WASM code of the profile's mods differs". It
  does not name the mod, so it never names the wrong one, and twelve WASM
  mods take one of the 8 groups a game may have. When the 8 groups are full,
  game folders make room under the group `more/data` ("other game data"),
  and the groups `kotor2-lent`, `profile` and `wasm` always keep their own
  places.
- A mod's ID is at most 64 bytes long (`record::MOST_MOD_ID_BYTES`), so that
  an ID with a group prefix fits in a co-op refusal (96 bytes) and in a join
  request (128 bytes).
- A recording names the digest of the profile its level was built with
  (`Recording::profile`). The file has it as an extra part after the
  installs, which starts with the tag `PROF`. A recording made without a
  profile has no such part, so its file is the same as before, and older
  recordings read as made without a profile. The format's version did not
  change. A replay in a level built with another profile, or without the
  recording's, stops before the first step with a message that says which
  profile the recording needs. `kjk sim replay --profile <file>` replays a
  recording with a profile.

### Building a mod's module

`kjk mod build <folder>` builds the Rust crate in the mod's `wasm` folder
with `cargo build --release --target wasm32-unknown-unknown`, into a folder
outside the mod's folder. It checks the module before it writes it, so a
module that fails the check is not written. It then writes the module to
the file `[wasm].module` names, makes the folders on the way, and prints
the module's size and BLAKE3 hash. The crate needs the link options of the
section "What a mod's module must be", in its own `.cargo/config.toml`.

`kjk mod check <folder>` checks the module with `wasm_host::validate` and
checks that it exports every hook function the section lists. Each key of
`rules` must be a number the mod's rule files set. Each label of `rows`
must be in the merged table when a game install is found. When the
module's file is not there but the mod has a `wasm` crate, it builds the
crate outside the mod's folder and checks the result. The repository keeps
only the source of the sample's module, so the check of the sample builds
it.

### Builds without the feature

A build without the cargo feature `wasm-mods` refuses to open a profile
with a WASM mod, and `kjk mod check` refuses such a mod. The message names
the mod and the feature. The release build of `kjk` turns the feature on.
With it, the release binary of `kjk` on an Apple M-series Mac is 238,578,944
bytes, 11,497,888 bytes (5.1%) more than the 227,081,056 bytes without it
(December 2026, `cargo build --release -p launcher`).

## The compiled-module cache

`Host::new` uses the machine's store (`crates/store`, `docs/IMPORT.md`)
as a cache of compiled modules, under the kind `wasm/module-v1`. The key is
the hash of the module's bytes, the Wasmtime version and the system
(processor and operating system). A cached file that Wasmtime refuses, for
example one from another configuration, is compiled again and replaced.
`Host::with_cache(None)` runs without a cache.

## The tests

The test guests are Rust source in `crates/wasm_host/guests`, a cargo
workspace outside the main one. No `.wasm` file is in the repository. The
approved test `phase2a3_wasm_host` builds the guests with
`cargo build --release --locked --target wasm32-unknown-unknown` into its
scratch folder (`target/tmp/wasm-guests`). `rust-toolchain.toml` lists the
target, so `rustup` installs it. Where the target is missing, each test
prints why and passes without running. With `KJK_WASM_TESTS=required` it
fails instead.

The guests:
- `doubler` offers all five hooks. Each doubles a number of its input or its
  output.
- `counter` adds 1 to a counter in a `static` on every call.
- `spin` loops forever in its damage hook, and returns the status 3 from its
  lightsaber move hook.
- `trig` calls the three trig imports, does float math with `+ - * /`, and
  makes a NaN by dividing 0 by 0. It writes the bits of every result.

The test pins the BLAKE3 digest of the outputs and the fuel of fixed calls
of `doubler`, `counter` and `trig`, and the digest of the four guests'
bytes.

The workflow `.github/workflows/wasm-determinism.yml` runs the test and the
layout test on Linux, Windows and macOS when `crates/wasm_host`,
`crates/mod_abi`, these tests or the workflow change. Each system writes its
digests to a file, and the last job compares the three files.
