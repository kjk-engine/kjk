# WASM mods (`wasm_host`, `mod_abi`)

A WASM mod is a WebAssembly module that offers one or more of the five
hooks of `sim_core::hooks` (`docs/SIM.md`, section "Hooks"). The base game
stays native Rust. WebAssembly is only for mods. The crate `wasm_host`
loads and runs such a module in Wasmtime, and its adapters put the module's
hooks into a `HookList` beside native hooks.

Nothing in the game loads a WASM mod yet. The game reaches `wasm_host` only
through its cargo feature `wasm-mods`, which is off by default. Without the
feature, Wasmtime is not part of the game's build.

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
- WebAssembly code may use 512 KiB of the native stack in one call
  (`wasm_host::WASM_STACK_BYTES`). This is Wasmtime 51's default, and the
  host sets it so that a newer Wasmtime with another default does not
  change it.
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
- It has more than 20,000 functions (`wasm_host::MOST_FUNCTIONS`), counting
  both imported and defined functions.
- It has a mutable global that it does not export. The host could not
  reset it between calls.
- It has more than 16 mutable global exports
  (`wasm_host::MOST_EXPORTED_MUTABLE_GLOBALS`). Each export name of a
  mutable global counts toward this limit, so a module cannot slow down the
  reset between calls by exporting many mutable globals or one mutable
  global under many names.
- It has a passive data segment or a passive element segment. A call
  could drop such a segment, and the host could not undo that.
- It has more than one table (`wasm_host::MOST_TABLES`), or a table that
  declares no maximum or a maximum above 16,384 slots
  (`wasm_host::MOST_TABLE_SLOTS`).
- It has an instruction that changes a table: `table.set`, `table.fill`,
  `table.copy`, `table.grow`, `table.init` or `elem.drop`. It also may not
  have `memory.init` or `data.drop`. A table is therefore the same in every
  call as after loading, and the host never resets it.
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
  host copies before each call is then 64 KiB for a small mod. Without
  this option the stack is 1 MiB, and the host copies more than 1 MiB
  before each call, which takes about 16 times as long.
- `-C link-arg=--export=__stack_pointer` exports the stack pointer, a
  mutable global.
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
| `init_post_load` | `void init_post_load(void)` | Runs once after loading, with 100,000,000 units of fuel. The host saves the module's image after it. |
| `io_buffer` | `uint8_t *io_buffer(void)` | Returns the address of the I/O buffer: 4,096 bytes (`IO_BYTES`), at an address that is a multiple of 8. `mod_abi::export_io_buffer!()` defines it. |
| `kjk_on_damage` | `int32_t kjk_on_damage(const uint8_t *input, uint32_t input_len, uint8_t *output, uint32_t output_len)` | The input is a `DamageCtx` (24 bytes) followed by the target's running effects as `LastingView`s (32 bytes each, at most 126). The output is a `DamageMod` (16 bytes). |
| `kjk_tick` | the same | The input is a `StatusStep` (16 bytes): the step's end `now_ms`, its length `dt_ms`, and the number of entries `count`. The output is `count` `StatusEntry`s (40 bytes each) followed by `count` `StatDelta`s (8 bytes each), at most 85 of each (`MOST_STATUS_ENTRIES`). |
| `kjk_apply` | the same | The input is a `CastCtx` (96 bytes). The output is an `EffectCmds` (164 bytes). |
| `kjk_score` | the same | The input is an `AiView` (1,048 bytes). The output is a `TacticBids` (68 bytes). |
| `kjk_eval_move` | the same | The input is a `MoveActor` (8 bytes). The output is a `MoveMod` (12 bytes). |

For each call, the host writes the input at the start of the I/O buffer and
the output at the first multiple of 8 bytes after the input
(`mod_abi::wasm::output_offset`). The output contains the value as it is
before the call, for example the `DamageMod` that earlier hooks of the same
hit filled in. The function changes the output in place and returns 0. The
host writes every field of a value little-endian at its offset, and writes
0 into every padding byte, so a guest that reads a padding byte reads 0 on
every peer. The host reads the output back field by field and never reads
a padding byte.

### The status hook

The status hook runs once per step for all the running lasting effects of
all living characters. The host calls `kjk_tick` once for every 85 of
them. A step with 160 entries is therefore 2 calls, one with 85 entries
and one with 75. Each call has the same `now_ms` and `dt_ms`. The entries
come in the order of the characters' IDs and then of the slots, so a
character's entries can be split between two calls. A hook that treats
each entry on its own gives the same result however the entries are
split.

The I/O buffer stays at 4,096 bytes. A call with 85 entries takes 16 bytes
of input and 4,080 bytes of output, which fills it. A larger buffer would
make the module's memory larger, and the host copies the whole memory
before every call of every hook.

Each `StatusEntry` is a `LastingView` (`slot`, bytes 0 to 31), the
bearer's ID (`bearer`, byte 32) and a number that is always 0
(`reserved`, byte 36). Bytes 26 to 31 of the slot are padding. A hook may
change the slot, and the sim keeps the changes to `amount`, `of`, `third`
and `until` for the kinds of effect mods may use. The host does not read
back what a hook writes into `bearer`, `reserved` or the padding. Each
`StatDelta` starts at 0, and the hook writes what it adds to the bearer
of the entry with the same index. `mod_abi::wasm::status_call(input,
output)` returns the step and the two slices for a Rust mod.

### Bounds the host applies

After a call that succeeds, the host holds the output within the hook's
bounds before the sim sees it. A damage factor above 4000 thousandths is
lowered to 4000 (`DamageMod::bounded`). A bid's score above 1000 is lowered
to 1000 (`TacticBids::bounded`, `MOST_BID_PERMILLE`). Each lightsaber move
factor is held between 500 and 2000 (`MoveMod::bounded`). The sim applies
the same bounds again after each hook of a list. Each power hook fills in
an `EffectCmds` of its own that starts empty, so the guest never sees
another hook's commands.

A mod may import these functions from the module `kjk`. Each is one of
`collision::trig`'s functions, which return the same bits on every system.
`mod_abi::wasm::host` has safe wrappers for a Rust mod.

| Import | C signature | Result |
|---|---|---|
| `sin_cos_deg` | `uint64_t sin_cos_deg(float degrees)` | The sine's bits in the low 32 bits and the cosine's bits in the high 32 bits. |
| `sin_cos` | `uint64_t sin_cos(float radians)` | The same for an angle in radians. |
| `atan2_deg` | `float atan2_deg(float y, float x)` | The angle of the vector (x, y) in degrees. |

When an input is infinite or NaN, `sin_cos_deg` and `sin_cos` return a
sine of 0 and a cosine of 1, and `atan2_deg` returns 0. A NaN made by the
host is not canonicalized as a NaN made by the module is, so without these
checks its bits could differ between x86 and ARM processors. The approved
test calls the three imports with infinities and NaNs, one of them with the
sign bit and a payload, and the digest of the results is pinned on all
three systems.

## Loading and calling

`Guest::load(&host, &validated)` compiles the module, instantiates it, runs
`init_post_load`, asks `io_buffer` for the buffer's address, and saves the
image. The image is the whole memory and the value of every exported
mutable global, in the order of the export names.

`Guest::call(export, input, output)` puts the image back, writes the input
and the output, sets the fuel to `CALL_FUEL`, and calls the export. When the
export returns 0, `output` becomes what the guest left there. The adapters
write the input and the output straight into the module's I/O buffer and
read the output straight from it, so a call copies each value once.

While the module starts, its memory may grow to 256 pages and its table to
16,384 slots. Once `init_post_load` has returned, a `memory.grow` or a
`table.grow` traps. The call then faults, and its output is discarded. The
memory keeps its size, so the next call puts the image back as usual. A
module is never started a second time, so `init_post_load` and its
100,000,000 units of fuel run only once.

A guest therefore keeps no state between calls. A counter in a `static`
reads on every call the value that `init_post_load` left. The approved test
shows this with the guest `counter`, and with a module built in the test
that changes a mutable global and its memory on every call.

One call of the doubling guest's damage hook, with the reset of its 64 KiB
image, took between 0.61 and 1.13 microseconds on an Apple M-series Mac
(release build, 20,000 calls, six runs). On 2026-12-06 six more runs on
the same Mac took between 0.60 and 0.62 microseconds. In those runs, one
step of the guest's status hook with 160 entries, which is 2 calls, took
between 2.32 and 2.51 microseconds. That is between 1.16 and 1.26
microseconds per call, and between 14 and 15 nanoseconds per entry. One
call per entry would have taken about 160 times 0.6 microseconds, or 100
microseconds. Before 2026-12-06 the host copied
each value twice, through a buffer of 4 KiB, reset the table slot by slot
on every call, and found the hook function by its name. That host took
between 0.75 and 1.35 microseconds in the same six runs. A version that
compared the memory with the image in pieces of 1 KiB and copied only the
pieces that differ took between 1.59 and 2.24 microseconds, so the host
copies the whole memory.

## Fuel

`CALL_FUEL` is 1,000,000 units for every call, on every peer. Wasmtime 51
spends one unit for each WebAssembly instruction, except `nop`, `drop`,
`block`, `loop`, `unreachable`, `return`, `else` and `end`, which cost
nothing. The bulk memory instructions `memory.fill` and `memory.copy` also
cost one unit per byte they touch. The largest call of the test guests uses
1,974 units. A guest that loops forever stops after about 45 microseconds
on an Apple M-series Mac. Because the count depends only on the WebAssembly
instructions and the bytes they fill or copy, a call that runs out of fuel
runs out at the same point on every peer.

## Faults

`ModFault` has four variants, and each names the mod's ID:
- `Invalid`: the module was refused by `validate` or could not be loaded.
- `Trap`: the call trapped, for example on an out-of-bounds access, an
  `unreachable` instruction, or a `memory.grow` during a call.
- `FuelExhausted`: the call used all of its fuel.
- `BadOutput`: the export returned a status other than 0, or wrote an
  `EffectCmds` or a `TacticBids` with a length above its limit of 8.

A fault during a call discards the call's output. The hook's output keeps
the value it had before the call, and the sim continues as if the hook had
not run. The adapter's `GuestHandle` counts the faults and keeps the last
one. It prints the 1st, 10th, 100th, 1,000th fault and so on, at every
power of 10, to standard error with the mod's ID and the count. A mod that
faults on every call therefore prints a few lines and not one line per
call, and a new kind of fault that starts later is still printed.

A guest that recurses very deeply can overflow Wasmtime's native stack,
which is 512 KiB (`wasm_host::WASM_STACK_BYTES`). The depth at which this happens depends on the processor,
so such a guest could trap on one system and not on another. The fuel
limit does not prevent this. A mod must not recurse deeply.

## The adapters

`WasmDamageHook`, `WasmStatusEffect`, `WasmPowerEffect`, `WasmAiTactic` and
`WasmSaberMove` each keep a `GuestHandle` and implement one hook trait.
Each hook call is one guest call, except that `WasmStatusEffect` writes
`tick_all` and makes one guest call for every 85 entries of the step. Its
`tick` passes a single entry the same way. `new(&handle)` refuses a guest
that does not export the hook's function. Several adapters of one module
use one handle.

The hook traits take `&self`, so a handle keeps its `Guest` behind a
`Mutex`. The sim calls hooks from one thread, so the lock is never waited
for.

## The compiled-module cache

`Host::new` uses the machine's store (`crates/store`, `docs/IMPORT.md`)
as a cache of compiled modules, under the kind `wasm/module-v2`. The key
(`Host::cache_key`) is the hash of the module's bytes, the Wasmtime
version, the system (processor and operating system), and the engine's
compatibility hash (`Engine::precompile_compatibility_hash`). That hash
changes with every setting of the engine and of the processor that a
compiled module depends on.

A cached file is the BLAKE3 hash of the compiled module followed by the
compiled module. The host checks the hash before it gives the bytes to
Wasmtime, because Wasmtime trusts a compiled module and runs its code. A
file whose hash does not match, for example one cut short when the
machine lost power, is never loaded. The module is compiled again and the
file is replaced. So is a file that Wasmtime refuses. `Host::with_cache(None)`
runs without a cache.

## The tests

The test guests are Rust source in `crates/wasm_host/guests`, a cargo
workspace outside the main one. No `.wasm` file is in the repository. The
approved test `phase2a3_wasm_host` builds only with the cargo feature
`wasm` of `approved_tests`, so the `ci` workflow's tests job neither
builds Wasmtime nor runs it. The workflow `wasm-determinism` (below) runs
it with `--features wasm`. Locally it runs with
`cargo test --release -p approved_tests --features wasm --test phase2a3_wasm_host`.
The test builds the guests with
`cargo build --release --locked --target wasm32-unknown-unknown` into its
scratch folder (`target/tmp/wasm-guests`). `rust-toolchain.toml` lists the
target, so `rustup` installs it. Where the target is missing, each test
prints why and passes without running. With `KJK_WASM_TESTS=required` it
fails instead.

The guests:
- `doubler` offers all five hooks. Each doubles a number of its input or its
  output. Its status hook also writes over each entry's bearer and
  reserved number, which the host ignores. Its tactic hook bids scores
  above 1000, which the host lowers.
- `counter` adds 1 to a counter in a `static` on every call.
- `spin` loops forever in its damage hook, and returns the status 3 from its
  lightsaber move hook and its status hook.
- `trig` calls the three trig imports, does float math with `+ - * /`, and
  makes a NaN by dividing 0 by 0. It writes the bits of every result.

The test pins the BLAKE3 digest of the outputs and the fuel of 27 fixed
calls of `doubler`, `counter` and `trig`, and the digest of the four
guests' bytes. One of the fixed status steps has 90 entries, so it is
split into 2 calls. A change to a guest's source, to its link options or
to a value type of `mod_abi` changes the second digest. A step of 200
status entries is checked to give each entry the same result as a step
of that entry alone.

Other modules are built in the test with `wasm-encoder`. They show that
these are refused: an unexported mutable global, more than 16 mutable
global exports (whether separate globals or one global exported under many
names), more than 20,000 functions, a passive data segment, a passive
element segment, two tables, a table without a maximum or with more than
16,384 slots, and a hook with `table.set` or `table.grow`. A hook that
fills 16 MiB in a loop with `memory.fill` runs out of fuel quickly. A hook
that grows its memory traps, and so does a hook that runs `unreachable`. A
hook that writes a list longer than its limit makes a `BadOutput` fault.
The cache test changes a byte of a cached file, cuts one short and empties
one, and each time the module is compiled again with the same outputs.

The workflow `.github/workflows/wasm-determinism.yml` runs the test and the
layout test on Linux, Windows and macOS when `crates/wasm_host`,
`crates/mod_abi`, `crates/sim_core`, these tests, the manifest of
`approved_tests`, `crates/collision/src/trig.rs`, `rust-toolchain.toml`,
`Cargo.lock` or the workflow change. A pull request that changes any of
them therefore runs the WASM tests there. The `ci` workflow runs only the
layout test, which needs no Wasmtime, and its clippy job builds
`wasm_host`. Each system writes its
digests to a file, and the last job compares the three files.
