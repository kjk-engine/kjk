# WASM mods (`wasm_host`, `mod_abi`)

A WASM mod is a WebAssembly module that offers one or more of the hooks of
`sim_core::hooks` (`docs/SIM.md`, section "Hooks"), hears events, or answers
the questions of other mods. The base game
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
- It imports a function that this document does not name, or imports one
  with another type. The functions are the three trig functions below, those
  of `kjk.store@1` and `kjk.interop@1` (section "Values, events and
  services"), and those of the module `"kjk_sim"` (section "Sim ABI v7"). A
  module that imports a clock, WASI or a memory is refused.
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
- It does not export `init_post_load: [] -> []`,
  `io_buffer: [] -> [i32]`, and `kjk_abi_version: [] -> [i32]`. A module
  without `kjk_abi_version`, or whose version does not match
  `mod_abi::wasm::ABI_VERSION`, is refused with `"rebuild this mod with the
  current kjk"`.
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
| `init_post_load` | `void init_post_load(void)` | Runs once after loading, with 100,000,000 units of fuel. The init numbers are in the I/O buffer while it runs (section "Init numbers"). The host saves the module's image after it. |
| `io_buffer` | `uint8_t *io_buffer(void)` | Returns the address of the I/O buffer: 4,096 bytes (`IO_BYTES`), at an address that is a multiple of 8. `mod_abi::export_io_buffer!()` defines it. |
| `kjk_abi_version` | `uint32_t kjk_abi_version(void)` | Returns `mod_abi::wasm::ABI_VERSION`. `mod_abi::export_io_buffer!()` defines it. |
| `kjk_on_damage` | `int32_t kjk_on_damage(const uint8_t *input, uint32_t input_len, uint8_t *output, uint32_t output_len)` | The input is a `DamageCtx` (32 bytes, including `spell`, `lasting_count`, `comp_count`) followed by `LastingView`s (32 bytes each) and packed `CompHeader` + aligned payload rows for attacker/target. The output is a `DamageMod` (16 bytes) followed by either a direct `NOTICE_TRAILER_MAGIC` notice block or a `u32` component write count (`0..=16`), packed `CompWriteHeader` + payload records, and an optional trailing notice block. |
| `kjk_tick` | the same | The input is a `StatusStep` (16 bytes): the step's end `now_ms`, its length `dt_ms`, and the number of entries `count`. The output is `count` `StatusEntry`s (40 bytes each) followed by `count` `StatDelta`s (8 bytes each), at most 85 of each (`MOST_STATUS_ENTRIES`). |
| `kjk_apply` | the same | The input is a `CastCtx` (96 bytes). The output is an `EffectCmds` (164 bytes). |
| `kjk_score` | the same | The input is an `AiView` (1,048 bytes). The output is a `TacticBids` (68 bytes). |
| `kjk_eval_move` | the same | The input is a `MoveActor` (16 bytes, including `inputs: u64` with the mod's own held bits shifted to bit 0) followed by packed `all_peers` component rows for the actor (`authority_only` rows are never passed because this hook runs in client prediction). The output is a `MoveMod` (12 bytes). |
| `kjk_on_action` | the same | The input is an `ActionCtx` (32 bytes, including `inputs: u64`, `tag: u16`, `payload_len: u16`) followed by up to 64 payload bytes. The output is an `EffectCmds` (164 bytes). |
| `kjk_component_tick` | the same | Host-only per-step hook over one component table. The input is a `ComponentStep` (24 bytes: `now_ms`, `dt_ms`, `comp_index`, `count`, `stride`). The output holds `count` `(ComponentRowHeader, [u8; stride])` rows (set `COMP_FLAG_REMOVE` to delete a row) followed by `count` `StatDelta`s (8 bytes each), chunked to fit `IO_BYTES` (4,096 bytes). |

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

`Compiled::new(&host, &validated, &numbers)` compiles the module (through
the compiled-module cache) and links its imports. It keeps the init
numbers `numbers`. `Compiled::guest()` starts a new guest from it: it
instantiates the module, asks `io_buffer` for the buffer's address, writes
the init numbers at the start of the buffer, runs `init_post_load`, and
saves the image. Starting a guest compiles nothing. `Guest::load_with(&host,
&validated, &numbers)` does both steps for one guest, and
`Guest::load(&host, &validated)` does the same with no numbers. The image is
the whole memory and the value of every exported mutable global, in the
order of the export names.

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

## Values, events and services

Two sets of functions let a module keep values in the save and work together
with other mods. Each set is a capability with a version. A mod names the
ones that it uses in its `mod.toml`:

```toml
[requires]
interfaces = ["kjk.store@1", "kjk.interop@1"]
```

A profile is refused when this kjk does not have a capability that a mod
names. A module is refused when it uses a capability that its mod does not
name. Both messages name the capability. The version is also part of the name
of the import module, so a module that was built for version 1 goes on
working when a version 2 is added. The crate `mod_abi` has safe functions for
both sets (`mod_abi::interop`). An older Sim ABI number is not affected.

`kjk.store@1` is the import module `kjk_store_v1`.

| Function of `mod_abi::interop::store` | What it does | Fuel |
|---|---|---|
| `get(scope, key, buffer)` | Reads a value of the mod. | 100 |
| `set(scope, key, value)` | Keeps a value. | 200 |
| `remove(scope, key)` | Forgets a value. | 200 |
| `read_exported(mod, scope, key, buffer)` | Reads a value of another mod, which has to export it (`[kv].exported_prefixes`). | 100 |
| `component(component, entity, row)` | Reads the row of one of the mod's components. | 100 |
| `set_component(component, entity, row)` | Changes the row. | 200 |
| `remove_component(component, entity)` | Removes the row. | 200 |
| `random()` | Gives a random number. A replay gets the same one. | 200 |

A value with the scope `SCOPE_HOST` stays with the host. A value with
`SCOPE_EVERYBODY` goes to every player's game. The limits are those of the
mod's section `[kv]` (`docs/modding-sdk/tier2-spec.md`).

`kjk.interop@1` is the import module `kjk_interop_v1`.

| Function of `mod_abi::interop::interop` | What it does | Fuel |
|---|---|---|
| `has_service(interface)` | Whether a mod of the profile answers questions to `interface`. | 100 |
| `call(interface, method, request, out)` | Asks that mod. Question and answer have at most 4,096 bytes each. | 200, and what the other mod uses |
| `send(topic, payload, actors)` | Sends an event. | 200 |
| `notify(seat, tag, payload)` | Tells one player's game something, or all of them. | 200 |

Only the host runs these functions. They work in `kjk_on_event`,
`kjk_service_call`, `kjk_on_save_upgrade`, `kjk_on_action`,
`kjk_combat_tick` and `kjk_on_mode_change`. In every other hook they answer
`SIM_ERR_UNAVAILABLE`, because those hooks also run in the prediction of a
player's own game or inside a hit.

### Hearing events (`kjk_on_event`)

The mod names the topics under `[events.subscribe]` and lists `kjk_on_event`
in `[wasm.hooks]`. The table of topics, the filters and the limits are in
`docs/modding-sdk/tier2-spec.md`. The input is an `EventCtx` (48 bytes), then
the topic, then the text of the event. `mod_abi::interop::Event::read` reads
all three. The function has no output, and 250,000 units of fuel. When it
fails or returns an error, the host undoes everything that this call did.

### Answering other mods (`kjk_service_call`)

The mod names its interface under `[[provides]]` and lists
`kjk_service_call` in `[wasm.hooks]`. It calls
`mod_abi::export_service_buffer!()` once, because a question can be larger
than the I/O buffer. `mod_abi::interop::question` reads the arguments, and
`Question::answer` or `Question::refuse` writes the answer.

- The method is a number. `mod_abi::interop::method("price")` turns a name
  into it. A script uses the same rule, so both sides only agree about the
  name.
- A service runs in an instance of its own. It can read its mod's values and
  cannot change anything. A function that changes something answers
  `SIM_ERR_PERMISSION` there.
- The questions can be nested 4 deep. A service that is already waiting for
  an answer in the same chain is not called again, and the caller gets
  `RPC_ERR_CYCLE`.
- The fuel of the service is taken from the fuel of the caller.

`samples/mods/bounty-prices` hears two events and answers one question. Its
module has 2.5 KiB.

### What each mod costs

A meter counts the calls, the fuel, the time and the failed calls of each
mod. `SimWorld::mod_costs` gives the numbers, together with the events that
the mod received and lost. The simulation never reads them, so they cannot
change a result. The console command `mods costs` shows them, and
`kjk playthrough --mod FOLDER` writes them into `facts.json`.

## The adapters

`WasmDamageHook`, `WasmStatusEffect`, `WasmPowerEffect`, `WasmAiTactic`,
`WasmSaberMove`, `WasmModAction`, and `WasmComponentTick` each keep a
`GuestHandle` and implement one hook trait.
Each hook call is one guest call, except that `WasmStatusEffect` writes
`tick_all` and makes one guest call for every 85 entries of the step. Its
`tick` passes a single entry the same way. `new(&handle)` refuses a guest
that does not export the hook's function. Several adapters of one module
use one handle.

The hook traits take `&self`, so a handle keeps its `Guest` behind a
`Mutex`. Each world has guests of its own (section "Mods in a profile"),
and a world calls its hooks from one thread, so the lock is never waited
for. The fault count and the last fault belong to one world's guest.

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
  at least one function, and only names that `record::WASM_HOOKS` has.
- `rules` and `rows` name the init numbers (section "Init numbers").
  Together they may name at most 64.

`capabilities.wasm = true` and the `[wasm]` section go together. A manifest
with only one of them is refused.

When the game opens an install with a mod profile
(`kjk_game::installs::Install`), it reads each WASM mod's module
(`session::mod_hooks::wasm_mods`, with `record::read_wasm_module`). The
module's path, after links are followed, must be inside the mod's folder,
and the file may be at most 8 MiB (`record::MOST_WASM_BYTES`). The game
checks the size before it reads more than that. The manifest refuses a
module path with a `\` or a `:` (a drive letter) on every system. The first
level the install plans loads the modules (`mod_hooks::hooks_of`): it
validates each one, checks that it exports every hook function its section
lists, compiles it with its init numbers (`wasm_host::Compiled`), and
starts it once to check that `init_post_load` runs. A profile with no WASM
mod makes no Wasmtime engine. The result, a `ProfileMods`, implements
`sim::hooks::ModHooks`, and `Installer::prepare_with` puts it on every level
it plans (`sim::Level::with_mods`). A load that fails is not kept, so the
next level the install plans tries again.

`ProfileMods::hooks` starts new guests from the compiled modules, one per
module, each time a world takes the level's hooks. Starting a guest
compiles nothing. Two worlds of the same level, such as the live world and
a co-op client's rebase thread, therefore have guests of their own. They
never wait for each other's lock and never count each other's faults.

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

- The profile's simulation digest (`ProfileMount::sim_content_digest_with_stock`)
  hashes only simulation-affecting files across the active layers, including
  each `[wasm]` module's bytes. Co-op peers compare it as the world group
  `profile`. Presentation-only files and `[view_wasm]` modules stay out of
  this digest, while local caches still key by the full content digest of
  every active layer.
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
- A recording names the sim-affecting digest of the profile its level was
  built with (`Recording::profile`). The file has it as an extra part after
  the installs, which starts with the tag `PRF2` (older recordings written
  before sim-only digests used `PROF`). A recording made without a profile
  has no such part, so its file is the same as before, and older recordings
  read as made without a profile. The format's version did not change. A
  replay in a level built with another profile, or without the recording's,
  stops before the first step with a message that says which profile the
  recording needs. `kjk sim replay --profile <file>` replays a recording
  with a profile.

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
`cargo test --release -p approved_tests --features wasm --test wasm phase2a3_wasm_host::`.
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

The workflow `.github/workflows/wasm-determinism.yml` runs the WASM host,
mod, ABI layout, timing, handshake, notice, view WASM, and sample view mod
tests on Linux, Windows, and macOS when `crates/wasm_host`,
`crates/mod_abi`, `crates/sim_core`, the sample mod crates, sim hook and
notice sources, `crates/record/src/manifest.rs`, `crates/session/src/mod_hooks.rs`,
these tests, the manifest of `approved_tests`, `crates/collision/src/trig.rs`,
`rust-toolchain.toml`, `Cargo.lock`, or the workflow change. A pull request
that changes any of them therefore runs the WASM tests there. The same
workflow also runs the checks of events, values and services
(`session::interop_probes`) with the two bounty samples and the guest
`relay`, and compares what they say and the hash of the run. The `ci`
workflow runs the non-WASM tests (`phase2a3_mod_abi_layout`,
`phase3_handshake`, `phase3_net_notices`, `phase3_ui_data_bus`, and
`phase3_ui_tokens_vfs`), which need no Wasmtime, and its clippy job checks
`wasm_host`. Each system writes its digests to a file, and the last job
compares the three files.

## Discrete mod notices (ABI v4)

Sim WASM modules built against `ABI_VERSION = 4` can append a
`NOTICE_TRAILER_MAGIC` (`0x4E4F_5443`) block after their hook output in
`kjk_on_damage`, `kjk_on_action`, and `kjk_component_tick` to emit discrete
`ModNotice` events (`mod_abi::wasm::write_notice_trailer`). Modules built
against `ABI_VERSION = 3` remain accepted.

In `kjk_on_damage`, the host accepts two trailer layouts after `DamageMod`:
- Direct notice trailer: write `NOTICE_TRAILER_MAGIC` immediately after
  `DamageMod` when the hook emits no component updates. Because valid component
  write counts are `0..=16`, the magic word is never parsed as a component
  write count.
- Component writes followed by notices: write a `u32` component write count
  (`0..=16`), the packed `CompWriteHeader` records and payloads, and then the
  `NOTICE_TRAILER_MAGIC` block immediately after the last aligned write.

In `kjk_component_tick`, `most_component_rows(stride)` reserves
`NOTICE_TRAILER_RESERVE` (640 bytes) after every batch so even a full batch
leaves room for 8 notices totaling 512 payload bytes. In `kjk_on_action`, the
host validates `EffectCmds::valid()` on both ABI v3 and ABI v4 and faults with
`BadOutput` without applying commands or notices if `len` exceeds
`MOST_EFFECT_CMDS`.

The host drains notices at the end of `SimWorld::advance` and enforces a
256-byte per-notice payload limit, 8 notices and 512 payload bytes per mod per
tick, and 16 notices and 1,024 payload bytes per seat per tick. Over co-op, the
host sends one batched `Message::ModNotices` (wire ID 24) per seat per tick
tagged with the simulation tick and scene epoch, and the client drops batches
from stale epochs and releases current-epoch batches once the presented
snapshot reaches their tick.

## Client-side view WASM modules (View ABI v1)

A mod with `capabilities.view_wasm = true` and a `[view_wasm]` section runs a
sandboxed presentation module on the client (`crates/wasm_host/src/view.rs`).
This section describes View ABI v1. The section "View ABI v2 and v3" below
lists the hostcalls that later versions add. View mods reuse the engine's
`wasmtime::Engine` and compiled-module cache.

### Manifest and subscriptions

A `[view_wasm]` table accepts `module` (a `.wasm` relative path inside the mod
folder), `priority` (integer, default 0; lower runs first), `components`
(`["<sim_mod_id>:<component_id>"]` for `all_peers` components), `targets`
(`["<sim_mod_id>"]` for `send_mod_input`), and `notices` (`["<sim_mod_id>"]`,
unique mod IDs for discrete notices). A view mod receives only notices emitted
by sim mods listed in its `[view_wasm].notices` array, and `ViewNoticeHeader::mod_index`
is the 0-based position in that array rather than the profile's load-order
`sim_mod_index`. `kjk mod check` validates `[view_wasm].notices` entries and
warns on profile checks when a subscribed mod is missing or has no `[wasm]`
section.

### Exports, imports, and hostcalls

Required exports are `memory`, `kjk_view_abi_version() -> i32`,
`kjk_view_init()`, and `kjk_view_frame()`. Allowed imports are the `"kjk"`
trig functions and these `"kjk_view"` hostcalls:

- Reads:
  - `read_frame_info(dst_ptr) -> i32`: writes a 32-byte `ViewFrameInfo`.
    `view_ms` matches `presented.current().time_ms` (frozen during pause).
    `own_entity` is the local player's active character ID and `target_entity`
    is the entity currently under the player's target block (or `NO_ID`).
  - `read_entities_batch(start, dst_ptr, dst_cap) -> i32`: writes 48-byte
    `ViewEntity` records starting at index `start`. `pos` is in game space
    (Z up, metres) at the entity's movement-box origin, which sits 0.61 m
    (24 units) above a player's soles. `yaw` is facing in degrees, `faction` is
    the effective faction ID, `entity_flags::HOSTILE` marks enemies of the
    local player's party, and `anim_id` is the torso `sim::motion::Anim` index
    (0 when the entity has no movement state).
  - `read_entity_by_id(entity_id, dst_ptr) -> i32`: writes one `ViewEntity`.
  - `read_component_batch(comp_idx, start, dst_ptr, dst_cap) -> i32`: writes
    packed `ViewCompHeader` + 4-byte-aligned rows for subscribed `all_peers`
    component `comp_idx`, starting at row `start`. `authority_only` components
    are never exposed.
  - `read_notices_batch(start, dst_ptr, dst_cap) -> i32`: writes packed
    `ViewNoticeHeader` + 4-byte-aligned payloads starting at index `start` in
    this view mod's filtered notice list.
- VFX (64 total VFX commands per frame; 16 total dynamic lights per frame):
  - `emit_visual(row, entity_id, x, y, z) -> i32`: spawns a `visualeffects.2da`
    row at `entity_id` or world position `(x, y, z)`.
  - `emit_burst(x, y, z, nx, ny, nz, r, g, b, count, radius, life_ms) -> i32`:
    spawns `count` (clamped to `1..=128`) colored sprite particles oriented in
    a hemisphere around `(nx, ny, nz)` expanding up to `radius` metres over
    `life_ms`.
  - `emit_beam(x0, y0, z0, x1, y1, z1, r, g, b, width, life_ms) -> i32`:
    draws a colored 3D beam line from `(x0, y0, z0)` to `(x1, y1, z1)` with
    width `width` (clamped to `0.01..=2.0` m) over `life_ms`.
  - `emit_light_pulse(x, y, z, r, g, b, strength, radius, life_ms) -> i32` and
    `emit_entity_glow(entity_id, r, g, b, strength, life_ms) -> i32`: emit
    dynamic point lights. Both count toward the 16-light per-frame limit.
- Audio (16 one-shot triggers per frame; 8 active loops per mod):
  - `emit_audio_2d(path_ptr, path_len, gain, rate) -> i32`: plays a 2D clip
    with clamped `gain` (`0.0..=2.0`) and `rate` (`0.25..=4.0`).
  - `emit_audio_3d(path_ptr, path_len, x, y, z, entity_id, channel, gain, rate) -> i32`:
    plays a spatial clip on that view mod's isolated channel `channel` (`0..=255`;
    channel 0 is additive, and channels `1..=255` replace an earlier sound on
    the same entity, mod, and channel).
  - `hold_audio_loop(path_ptr, path_len, x, y, z, gain, rate) -> i32`: keeps a
    3D loop playing while called each frame.
  - `stop_audio_channel(entity_id, channel) -> i32`: stops queued and active
    sounds on `entity_id` in this view mod's own `channel` slot without
    affecting base-game channels or other mods.
  - Audio paths must pass `mod_abi::view::is_safe_mod_rel_path` (relative ASCII
    path with `/` separators, no `\`, `:`, NUL, `..`, `.`, or leading `/`);
    invalid paths return `-1` immediately in the WASM host. Before reading, the
    host canonicalizes both the mod folder and target file to block escaping
    symbolic links, caps raw reads at 4 MiB, checks remaining space in the
    16 MiB per-mod decoded cache before decoding, decodes clips off the main
    thread (preloading `<mod_root>/audio/` at mount), and remembers up to 256
    failed or over-limit paths in a negative cache.
- `UiDataBus` (64 distinct keys per mod; 128-byte UTF-8 text cap; per-frame
  writes coalesced in a map keyed by bus key):
  - `bus_set_bool`, `bus_set_i64`, `bus_set_f32`, `bus_set_ratio`,
    `bus_set_str`, `bus_set_color`, and `bus_remove(key_ptr, key_len) -> i32`.
  - Every key is automatically prefixed as `mod:<mod_id>:<key>`.
  - `bus_remove` deletes a key written by the mod and frees its slot in the
    64-key limit. View ABI v1 has no icon or position values. View ABI v3
    adds them (section "The UI data bus, version 2").
- Actions:
  - `send_mod_input(target_idx, input_id_ptr, input_id_len, payload_ptr, payload_len) -> i32`:
    sends a declared `Action` input to `targets[target_idx]` with up to 64
    payload bytes, limited to 4 actions per simulation tick (not per rendered
    frame).
- Camera:
  - `set_camera_additive` and `set_camera_override`: both limit the camera
    position to 5 m from the stock camera position and trace it against solid
    walls. FOV delta is clamped to `-30..=+35`, override FOV to `20..=120`, and
    blend to `0..=1`. The player's `Aim` ray is recomputed from the final
    placed camera. Mod camera commands are ignored during conversations,
    cutscenes, fixed script cameras, spectating another player, and photo mode.

### Isolation, session resets, and fault recovery

View guests keep a live `Store` across frames, allow non-exported mutable
globals and linear memory growth up to 16 MiB (256 pages via `ResourceLimiter`),
and debit fuel inside every `"kjk_view"` hostcall (`50 + bytes/4` on batch
reads, `20` on single reads and outputs, `VIEW_FRAME_FUEL = 2_000_000`). On
`SceneSwap` or any trap or fuel exhaustion, partial frame outputs are
discarded, the mod's `UiDataBus` keys are cleared, and the host instantiates a
fresh `Store` from `InstancePre` and runs `kjk_view_init()`. Three consecutive
faults disable the guest until the next `SceneSwap`; a second circuit-breaker
trip disables it for the rest of the session.

Between sessions, `ViewModRuntime` unmounts when leaving to the main menu or
starting an unprofiled or client-mod-disallowed session, resets every guest,
audio clip cache, and `mod:` bus key at every session install, keys profile
mounts by a content digest over the view mods and sim mod indices, and skips
any view mod that fails to load with a logged warning without aborting later
mods.

## Engine API 0.3

A mod with `engine_api = "0.3"` in its `mod.toml` may use everything in
this section. The game still loads mods that declare `"0.1"` or `"0.2"`.
Engine API 0.3 is frozen: a later version of kjk keeps every struct
layout, hostcall name and value below as it is, and adds new ones only
under a new version number.

### Sim ABI v7

A sim module returns 7 from `kjk_abi_version()` to use these hooks and
imports. The host also runs modules that return 3, 4, 5 or 6
(`mod_abi::wasm::ABI_VERSION_V3` to `ABI_VERSION`).

Version 7 adds two exports. Both run on the host only. A co-op client
never runs them, and client prediction never runs them either.

| Export | C signature | What it does |
|---|---|---|
| `kjk_combat_tick` | `int32_t kjk_combat_tick(const CombatStepCtx *ctx, uint32_t dt_ms)` | Runs once per step while the game is running. The host does not run it while the game is paused, while a conversation or a cutscene holds the world, or during a minigame or a game of pazaak. One call may use up to 4,000,000 units of fuel (`COMBAT_TICK_FUEL`). |
| `kjk_on_mode_change` | `int32_t kjk_on_mode_change(const ModeChangeCtx *ctx, uint32_t is_active)` | Runs when a player turns the mod's switchable `[sim]` mode on or off. `ctx->flags` has bit 0 (`mode_change_flags::INITIAL`) set for the first call after the game loads the profile, and bit 1 (`mode_change_flags::PAUSED`) set when the switch happens while the game is paused. |

Both hooks read the world through the imports of the module `"kjk_sim"`
and change it only by emitting commands. The imports are these:

- `list_active_combatants`, `read_actor_summary`, `read_combat_sheet`,
  `has_feat`, `has_power` and `query_inventory_consumables` read
  characters, their sheets and their items. A combatant's
  `PLAYER_CONTROLLED` flag marks the character a seat's commands move.
  That is the seat's own character, or the companion who leads the party
  in its place. While a companion leads, the seat's own character does not
  have the flag, and the mod's AI fights with it as with any other party
  member. Doors and placeables are not combatants, so
  `read_actor_summary` finds none for them.
- `check_relation`, `has_los` and `distance_m` compare two characters.
  `has_los` traces a line of sight through the level.
- `has_seen(observer, other)` returns 1 when the engine's perception says
  that `observer` sees `other` now, and 0 when it does not. A character
  always counts as seeing itself. A combat mode can use it for K1's rule
  that a defender's Dexterity counts only against an attacker the defender
  has seen.
- `query_round_anim` reads the combat round a character is playing, and
  `read_script_queue_head` reads the first action in a character's script
  queue.
- `read_component` and `write_component` read and write the mod's own
  components (`[components.<id>]`).
- `rng_next_u32` returns the next number of the mod's own random sequence.
  Each mod has a sequence of its own, saved with the game, so one mod's
  draws never change another mod's numbers.
- `read_mod_setting` reads a value the player chose for one of the mod's
  `[settings.<key>]` (`docs/MODS.md`).
- `emit_sim_cmd` asks the host to carry out a command (below).

Each read costs 25 units of fuel (`FUEL_SIM_QUERY`). A read of a sheet or
of an inventory costs 100 (`FUEL_SIM_SHEET_QUERY`), a line of sight costs
75 (`FUEL_SIM_LOS_QUERY`), and each command costs 50 (`FUEL_SIM_CMD`). An
import that fails returns a negative code: -1 when the data is not
available, -2 when the id names nothing, -3 for a bad pointer, -4 when the
mod may not do this, -5 when a limit is reached, -6 for a command the host
refuses, and -7 for a command that may not run while the game is paused.

`emit_sim_cmd` takes one of 17 commands (`mod_abi::sim_v7::sim_cmd`). One
hook call may emit at most 128 commands (`MAX_SIM_CMDS_PER_TICK`). The host
checks every command before it keeps it, and it carries out the commands
after the hook returns, in the order the mods emitted them.

| Tag | Command | What it does |
|---|---|---|
| 1 | `DEAL_COMBAT_BLOW` | Deals one blow from one character to another. |
| 2 | `PLAY_COMBAT_EXCHANGE` | Plays a paired attack and answer between two characters. Every peer receives the exchange in the snapshot, so both bodies play their clips at the same moment. |
| 3 | `START_CAST_POWER` | Starts a Force power. |
| 4 | `USE_CONSUMABLE` | Uses a medpac, a stim, a shield, a grenade or another item. |
| 5 | `SET_NAV_GOAL` | Walks or runs a character to a point or to another character. With `nav_flags::FACE_TARGET`, the character turns toward the goal when it arrives. |
| 6 | `CANCEL_NAV_GOAL` | Stops such a walk. |
| 7 | `FORCE_LEAP` | Makes a character leap at another character. |
| 8 | `ADVANCE_SCRIPT_ACTION` | Finishes the first action of a character's script queue. |
| 9 | `FIRE_SCRIPT_EVENT` | Fires a script event, such as the end of a combat round, on a character. |
| 10 | `SET_FIGHTER_TARGET` | Sets the character a fighter attacks. |
| 11 | `SET_COMBAT_UNTIL` | Keeps a character in combat until a given time. |
| 12 | `SWITCH_WEAPON_SET` | Swaps a character's weapon set. |
| 13 | `APPLY_TEMP_ROUND_MOD` | Changes a character's numbers for one combat round. |
| 14 | `EMIT_COMBAT_LOG` | Writes a line to the combat log. |
| 15 | `EMIT_FLOATING_FEEDBACK` | Shows floating text over a character. |
| 16 | `REQUEST_PAUSE` | Pauses the game, or resumes a pause the mod started (section "Co-op pauses and mode switches"). |
| 17 | `EMIT_MOD_NOTICE` | Sends a notice to the mod's view module (section "Discrete mod notices"). |

While the game is paused, only seven commands run: `SET_FIGHTER_TARGET`,
`SWITCH_WEAPON_SET`, `CANCEL_NAV_GOAL`, `EMIT_COMBAT_LOG`,
`EMIT_FLOATING_FEEDBACK`, `REQUEST_PAUSE` and `EMIT_MOD_NOTICE`. Any
other command returns -7 (`SIM_ERR_PAUSED_FORBIDDEN`).

Under `locomotion_mode = "ground_nav"`, a character's body and its
player's camera turn separately. A `SET_NAV_GOAL` with `FACE_TARGET` turns
the body toward the goal at the ground-nav turn rate after it arrives, and
a `FORCE_LEAP` turns the body toward its target. Neither turns the camera
of the player who plays that character.

### View ABI v2, v3 and v4

A view module returns 1, 2, 3 or 4 from `kjk_view_abi_version()`. The host
runs all four. The host refuses a module that imports a hostcall of a
higher version than the one it returns.

View ABI v2 adds six hostcalls. They are `read_entity_ext`,
`read_entities_ext_batch`, `read_view_inputs`, `has_los`, `set_look_steer`
and `set_world_marker`.

View ABI v3 adds seven hostcalls:

- `set_cursor_mode` chooses one of three cursors. The first is the
  game's own locked cursor with its crosshair. The second is a free,
  visible cursor. The third is a free cursor that hides while the player
  holds the right mouse button, so the player can turn the camera.
- `read_pointer_state` reads the cursor's position and its buttons.
- `read_ui_events` reads the right-clicks and wheel ticks that the
  player made over the mod's layout controls.
- `pick_world_at_cursor` finds the character or the point of the level
  under the cursor.
- `project_world_to_screen` turns a point of the level into a point on
  the screen.
- `bus_set_icon` and `bus_set_pos` write the two new values of the UI data
  bus (below).

The struct layouts of v1 and v2 are the same in v3.

View ABI v4 adds one hostcall and two flags:

- `read_reticle_point(entity_id, dst) -> i32` writes the point where the
  original games centre an object's targeting reticle, as three `f32`
  values in metres. It returns 12 when it writes the point. It returns 0
  when the engine has no point for the object, for example before its
  model is drawn. It also returns 0 for an entity that is not in the
  module's entity list, such as a hidden enemy. The engine
  takes the point from the object's posed model. For a creature it is the
  `head_g` node of the body model, then the `head_g` node of the head
  model, then the body model's `rootdummy` node. For a door or a placeable
  it is the model's `lookathook` node. `host::reticle_point` wraps the
  call.
- `frame_flags::IN_COMBAT` is set while the party is in combat, which is
  KOTOR's combat mode. KOTOR draws the selected hostile target's reticle
  as four red triangles while this mode is on.
- `pick_flags::NEAREST` marks a world pick that met no object along the
  cursor's ray. When the ray meets no object, the pick takes the object
  whose reticle point is nearest the cursor on the window, as KOTOR's
  cursor does. That point must be within 10% of the window's diagonal of
  the cursor. The object must be within 30 metres of the player's
  character, in front of the camera, and in sight of the camera. The
  pick's `world_pos`, `distance_m` and `walkable` still describe where the
  ray met the level.

A world pick in any version stands a creature's pick cylinder on its soles.
The cylinder's radius is the creature's `hitradius` from `appearance.2da`,
and its height is the height of its drawn model. When the player's Steady
Hover option is on, a pick keeps the object the cursor was over on the
last frame while the ray still meets that object.

The struct layouts of v1 and v2 are the same in v4.

### The UI data bus, version 2

The UI data bus is the table of values that view modules write and that
layout files read. Version 2 adds two kinds of value and five layout
keys. `docs/UI-LAYOUTS.md` describes each layout key in full.

- An `Icon` value names a picture. `bus_set_icon` writes it, and a
  control with `bind_icon` shows that picture.
- A `Vec2` value is a point on the screen with a flag that says whether
  it is shown. `bus_set_pos` writes it, and a control with `bind_pos`
  moves to that point, or hides when the flag is off.
- `unhide = true` shows a control of the game's own HUD again after a
  mod's layout hid it.
- `when_mode_active = true` (or a mod ID) draws a mod-added control, and
  lets the player click it, only while the matching switchable `[sim]` mode
  is on. When placed on a patched existing control, only the overlay's
  bindings, `unhide`, and events turn off while the mode is off; the base
  control keeps its normal visibility.
- `on_right_click`, `on_wheel_up` and `on_wheel_down` send a right-click
  or a wheel tick over the control to one of the mod's declared inputs.
  The mod's view module also reads the event with `read_ui_events`.

### Co-op pauses and mode switches

- Only the first player, who is the host's player, can turn a switchable
  `[sim]` mode on or off. The host's player can do this while the game is
  paused. That switch runs in a step in which no time passes, and the
  game stays paused after it. The mod's `kjk_on_mode_change` then sees
  `mode_change_flags::PAUSED`.
- A mod asks for an automatic pause with `REQUEST_PAUSE` and a reason tag.
  The engine records the pause as made by the host's seat and stores
  `ModPauseState` in the snapshot. A mod can no longer resume: `REQUEST_PAUSE`
  refuses `pause_flags::RESUME` and `pause_flags::FORCE` with
  `SIM_ERR_INVALID_CMD`.
- Any player may end any pause with `Action::Resume`, in both modes.
- A mod key with `pause_policy = "resume"` sends that player's `Action::Resume`
  before its action, ending the pause immediately.
- `may_command(actor)` returns 1 when the seat calling the running
  `kjk_on_action` hook may command `actor` (the seat's own controlled body,
  including a lent companion, or for the host's seat any party member no
  player controls) and 0 otherwise. `ActionCtx::reserved` carries the caller's
  seat in bits `0..=7`, bit 8 when set, and bit 9 while paused.
