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
feature `wasm-mods`. The program `kjk` turns it on by default, and so do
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
the workflow `wasm-determinism` (section "The tests") must pass again on
all four of its systems with equal digests, and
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
  services"), those of `kjk.economy@1` and `kjk.world@1` (section "Tables,
  trades and the campaign"), those of `kjk.faction@1`, `kjk.interact@1` and `kjk.view_tables@1` (the same section), those
  of `kjk.vehicle@1` and `kjk.space@1` (section "Vehicles"), and those of the module `"kjk_sim"` (section "Sim ABI v7"). A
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
  `io_buffer: [] -> [i32]`, and `kjk_abi_version: [] -> [i32]`.
- Its `kjk_abi_version` returns a number that kjk does not know. kjk accepts
  the versions 3 to 7. The newest one is `mod_abi::wasm::ABI_VERSION`. A
  module without `kjk_abi_version` or with another number is refused with
  `"rebuild this mod with the current kjk"`.
- It has a function that is newer than its version. `kjk_move_tick` needs
  version 5 or higher. `kjk_on_event`, `kjk_service_call` and
  `kjk_on_save_upgrade` need version 6 or higher. `kjk_combat_tick`,
  `kjk_on_mode_change` and every import from `kjk_sim` need version 7.
- It exports a hook function with a type other than
  `[i32, i32, i32, i32] -> [i32]`. The hooks `kjk_combat_tick` and
  `kjk_on_mode_change` have the type `[i32, i32] -> [i32]` instead.
- It exports `kjk_service_call` without
  `service_io_buffer: [] -> [i32]`, or it exports `service_io_buffer` with
  another type.
- It exports a function whose name begins with `kjk_` and is not a name of
  this document.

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
| `kjk_abi_version` | `uint32_t kjk_abi_version(void)` | Returns the version of the interface that the module was built with, from 3 to 7. `mod_abi::export_io_buffer!()` defines it, and it then returns `mod_abi::wasm::ABI_VERSION`. |
| `kjk_on_damage` | `int32_t kjk_on_damage(const uint8_t *input, uint32_t input_len, uint8_t *output, uint32_t output_len)` | The input is a `DamageCtx` (32 bytes, including `spell`, `lasting_count`, `comp_count`) followed by `LastingView`s (32 bytes each) and packed `CompHeader` + aligned payload rows for attacker/target. The output is a `DamageMod` (16 bytes) followed by either a direct `NOTICE_TRAILER_MAGIC` notice block or a `u32` component write count (`0..=16`), packed `CompWriteHeader` + payload records, and an optional trailing notice block. |
| `kjk_tick` | the same | The input is a `StatusStep` (16 bytes): the step's end `now_ms`, its length `dt_ms`, and the number of entries `count`. The output is `count` `StatusEntry`s (40 bytes each) followed by `count` `StatDelta`s (8 bytes each), at most 85 of each (`MOST_STATUS_ENTRIES`). |
| `kjk_apply` | the same | The input is a `CastCtx` (96 bytes). The output is an `EffectCmds` (164 bytes). |
| `kjk_score` | the same | The input is an `AiView` (1,048 bytes). The output is a `TacticBids` (68 bytes). |
| `kjk_eval_move` | the same | The input is a `MoveActor` (16 bytes, including `inputs: u64` with the mod's own held bits shifted to bit 0) followed by packed `all_peers` component rows for the actor (`authority_only` rows are never passed because this hook runs in client prediction). The output is a `MoveMod` (12 bytes). |
| `kjk_on_action` | the same | The input is an `ActionCtx` (32 bytes, including `inputs: u64`, `tag: u16`, `payload_len: u16`) followed by up to 64 payload bytes. For a key with a `channel`, an `ActionSeat` (16 bytes) follows them: the vehicle (`u32`), the place of the seat in the record (`u32`) and the number of the seat's name (`u64`). `payload_len` counts these 16 bytes too, and bit 10 of `reserved` (`ActionCtx::CALLER_IN_CRAFT`) is set. `ActionCall::seat()` reads them, and `ActionCall::payload()` leaves them out. From version 5 on, the packed component rows of the actor and the target follow at the next multiple of 4 bytes. The output is an `EffectCmds` (164 bytes). From version 5 on, component writes can follow it as in `kjk_on_damage`. `mod_abi::action_call` reads and writes all of it. |
| `kjk_component_tick` | the same | Host-only per-step hook over one component table. The input is a `ComponentStep` (24 bytes: `now_ms`, `dt_ms`, `comp_index`, `count`, `stride`). The output holds `count` `(ComponentRowHeader, [u8; stride])` rows (set `COMP_FLAG_REMOVE` to delete a row) followed by `count` `StatDelta`s (8 bytes each), chunked to fit `IO_BYTES` (4,096 bytes). |
| `kjk_move_tick` | the same | The input is a `MotionCtx` (120 bytes) followed by packed `all_peers` component rows of the character. The output is a `MotionOut` (56 bytes), optionally followed by component writes and a notice block (section "The movement hook"). |
| `kjk_on_save_upgrade` | the same | The input is a `SaveUpgradeCtx` (48 bytes). `from_schema` is the version of the mod's data in the save, and `to_schema` is the `schema_version` of the mod now. There is no output. The function changes the values, the tables and the component rows of the mod through `kjk.store@1`. When the call fails, the save is not loaded. |

The sections "Values, events and services", "Tables, trades and the campaign",
"Vehicles", "Decisions about space" and "Sim ABI v7" describe the other hooks.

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

### The movement hook

The host calls `kjk_move_tick` once in each step for each character of a
player, just before the character moves. It also calls it for every other
character that has a row in one of the mod's `all_peers` component tables. A
player's own game calls it too, to predict the player's movement. The
function cannot see which of the two calls it. `motion_require_feat` and
`motion_require_component` in `[wasm]` limit the calls to characters with a
certain feat or a certain component of the mod.

`MotionCtx` has the place, the speed and the view of the character, the keys
that the player holds, the Force points and the state of the ground. Lengths
are in units of 0.0254 m, so a speed of 100 is 2.54 m/s. The component rows
begin at the byte `comp_offset`, and `comp_count` says how many there are.

Each call starts with a `MotionOut` that changes nothing. When several mods
have the hook, the host adds their accelerations and their impulses and
multiplies their factors. An animation comes from the mod with the highest
`claim_priority`.

| Field of `MotionOut` | What it does | Limit |
|---|---|---|
| `accel` | Changes the speed in this direction, in units per second for each second. | 4,000 on each axis |
| `impulse` | Changes the speed at once, in units per second. | 1,500 on each axis |
| `gravity_permille` | Multiplies the gravity. 1,000 is the usual gravity. A negative number pulls the character up. | -2,000 to 2,000 |
| `air_accel_permille` | Multiplies how fast the character speeds up in the air. | 0 to 10,000 |
| `max_speed_permille` | Multiplies the running speed. | 250 to 3,000 |
| `flags` | The bits of `mod_abi::motion_out_flags`. They lift the character off the ground, switch the Force jump, the footsteps or the effects of a hard landing off for this step, and say that `legs_anim` and `torso_anim` count. | |
| `legs_anim`, `torso_anim` | The animations of the legs and of the upper body. | |

Component writes begin at the byte `writes_offset`, and at most 16 of them
count. They can change only `all_peers` tables. A notice block can follow
them. The host sends its notices only when the host itself made the call.
The speed is rounded to whole units after each step of 8 milliseconds, so an
acceleration below 62 has no effect. `mod_abi::motion_call` reads and writes
all of this for a Rust mod.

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
four systems of the workflow `wasm-determinism`.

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

`CALL_FUEL` is 1,000,000 units for a call, on every peer. The functions for
systems, events, vehicles and space have smaller limits, which their
sections name. All mods together have limits for each step as well
(`docs/modding-sdk/tier3-spec.md`, section "Limits of all mods together").
Wasmtime 51 spends one unit for each WebAssembly instruction, except `nop`, `drop`,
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
| `get(scope, key, buffer)` | Reads a value of the mod. | 800 |
| `set(scope, key, value)` | Keeps a value. | 3,000 |
| `remove(scope, key)` | Forgets a value. | 3,000 |
| `read_exported(mod, scope, key, buffer)` | Reads a value of another mod, which has to export it (`[kv].exported_prefixes`). | 800 |
| `component(component, entity, row)` | Reads the row of one of the mod's components. | 800 |
| `set_component(component, entity, row)` | Changes the row. | 3,000 |
| `remove_component(component, entity)` | Removes the row. | 3,000 |
| `random()` | Returns a random number. A replay gets the same one. | 800 |

A value with the scope `SCOPE_HOST` stays with the host. A value with
`SCOPE_EVERYBODY` goes to every player's game. The limits are those of the
mod's section `[kv]` (`docs/modding-sdk/tier2-spec.md`).

`kjk.interop@1` is the import module `kjk_interop_v1`.

| Function of `mod_abi::interop::interop` | What it does | Fuel |
|---|---|---|
| `has_service(interface)` | Whether a mod of the profile answers questions to `interface`. | 800 |
| `call(interface, method, request, out)` | Asks that mod. Question and answer have at most 4,096 bytes each. | 9,000, and what the other mod uses |
| `send(topic, payload, actors)` | Sends an event. | 3,000 |
| `permanent_id(id)` | Returns the permanent number of a character, a ship or a thing. Nothing else ever gets the same one, so it is right for logs and tables. | 800 |
| `entity_of(permanent_id)` | Returns the number that belongs to a permanent one. | 800 |
| `notify(seat, tag, payload)` | Tells one player's game something, or all of them. | 3,000 |

Only the host runs these functions. They work in `kjk_on_event`,
`kjk_service_call`, `kjk_on_save_upgrade`, `kjk_system_tick`,
`kjk_on_time_advance`, `kjk_actor_tick`, `kjk_price_quote`, `kjk_on_action`,
`kjk_on_craft_damage`, `kjk_part_tick`, `kjk_pilot_plan`, `kjk_combat_tick`
and `kjk_on_mode_change`. A function for prices can only
read, like a service. In every other hook they answer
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

### Tables, trades and the campaign

`docs/modding-sdk/campaign.md` explains what these functions do and which
limits they have. The names are in `mod_abi::campaign`. An error is one of the
`SIM_ERR_*` numbers.

The functions for tables belong to `kjk.store@1`. A table is named by the
number `mod_abi::interop::method` of its name.

| Function of `mod_abi::campaign::table` | What it does | Fuel |
|---|---|---|
| `get(table, key, out)` | Reads a row. | 2,000 |
| `set(table, key, value)` | Sets a row. | 3,000 |
| `remove(table, key)` | Removes a row. | 3,000 |
| `len(table)` | How many rows there are. | 800 |
| `scan(table, start, out, max_rows)` | Reads rows in the order of their keys, until `out` is full. | 800, and 50 for each row |

A key that is a number is passed as 8 bytes, with the highest byte first. An
unknown table and a key or a value of a wrong length return
`SIM_ERR_INVALID_CMD`. A full table returns `SIM_ERR_LIMIT`.

`kjk.economy@1` is the import module `kjk_economy_v1`.

| Function of `mod_abi::campaign::economy` | What it does | Fuel |
|---|---|---|
| `money(owner, currency)` | Reads a purse. | 800 |
| `items(owner, skip, rows)` | Reads what an owner has, sorted by the names of the items. | 800, and 50 for each kind of item that the owner has |
| `stock(store, skip, rows)` | The same for a store. | 800, and 50 for each kind of item that the store has |
| `cost(template)` | What an item is worth by the game's data. | 800 |
| `trade(number, actor, legs)` | Asks for a trade. | 2,000 |
| `restock(store, template, change)` | Asks for a change of a store's stock. | 2,000 |

A call of `items` or `stock` reads all kinds of items and uses fuel for each of them, also for those
that it leaves out. A party can have several hundred kinds. So read them with one or two calls and a
long list of rows, and not with many calls for a few rows each. A row has 40 bytes. The list also has
to fit into the stack of the module, which has 32 KB when the module is built as the samples are.

`kjk.world@1` is the import module `kjk_world_v1`.

| Function of `mod_abi::campaign::world` | What it does | Fuel |
|---|---|---|
| `clock()` | The campaign's clock in milliseconds. | 800 |
| `place(who)` | The area and the place of a character. | 2,000 |
| `find(tag, nth)` | An object by its tag. | 2,000 |
| `quest(quest)` | The stage of a quest. | 800 |
| `global(name, buffer)` | One of the game's global variables. | 800 |
| `skip_time(seconds)` | Asks for a skip of the clock. | 2,000 |
| `set_quest(quest, stage)` | Asks that a quest reaches a stage. | 2,000 |
| `encounter(name, near)` | Asks for the creatures of `[encounters.<name>]`. | 2,000 |
| `despawn(creature)` | Asks that a creature of the mod disappears. | 2,000 |

`kjk.faction@1` is the import module `kjk_faction_v1`. `docs/modding-sdk/factions.md` explains
what the functions do.

| Functions of `mod_abi::faction::faction` | What they do | Fuel |
|---|---|---|
| `reputation`, `relation`, `rank`, `wanted`, `group` | Read one fact. | 800 |
| `regard(a, b)` | How one character stands to another one. | 800 |
| `may_hurt(a, b)` | Whether an attack of one character does damage to another one. | 800 |
| `of_character(who, rows)`, `agreements(owner, skip, rows)` | Read rows. | 800, and 50 for each row |
| `add_reputation_of`, `add_fame`, `add_infamy`, `pardon`, `set_relation`, `join`, `set_rank`, `leave`, `start`, `end`, `set_wanted`, `clear_wanted`, `set_group`, `set_safe_zone`, `set_protected`, `set_disguise`, `clear_disguise`, `create`, `remove` | Ask for a change. | 2,000 |

`kjk.interact@1` is the import module `kjk_interact_v1`. `docs/modding-sdk/interactions.md`
explains what the functions do.

| Functions of `mod_abi::interact::interact` | What they do | Fuel |
|---|---|---|
| `hold_of`, `state_of`, `has_noticed` | Read one fact about a character. | 800 |
| `near(who, metres, buffer)` | The characters near another one, at most 64. | 800, and 50 for each character |
| `begin`, `cancel`, `set_unconscious`, `wake`, `set_stealth`, `make_noise`, `deal_blow` | Ask for a change. | 2,000 |

`kjk.view_tables@1` is the import module `kjk_view_tables_v1`. `docs/modding-sdk/screens.md`
explains what the functions do.

| Functions of `mod_abi::screens::sim_screens` | What they do | Fuel |
|---|---|---|
| `open`, `close` | Ask that a screen of a mod opens or closes for one player. | 2,000 |
| `set_value`, `send_page` | Ask that a player gets a value or the rows of a table. | 2,000 |
| `viewers(name, buffer)` | The players who have the screen open. | 800, and 50 for each player |

These functions work in `kjk_on_event`, `kjk_on_action`, `kjk_actor_tick`, `kjk_system_tick`,
`kjk_on_time_advance`, `kjk_part_tick` and `kjk_pilot_plan`. In `kjk_price_quote`, and in a service
that one of these functions asks, only the functions that read work. In every other hook they
answer `SIM_ERR_UNAVAILABLE`. The function of an event sees the area where the
event happened, and the function of an action sees the area of the player. A
system sees every area that is awake.

An action with `pause_policy = "run_zero_dt"` runs while the game is paused. The
functions that read work then. A function that asks for a change answers
`SIM_ERR_PAUSED_FORBIDDEN`, because no change is carried out during a pause.

### Running at a fixed rate (`kjk_system_tick`, `kjk_on_time_advance`)

The capability is `kjk.systems@1`, and `[wasm.system]` says how often the
function runs (`docs/modding-sdk/tier3-spec.md`, section "Systems"). The input
of both functions is a `SystemCtx` (64 bytes) with the time, the clock, the
skipped seconds and the cursor. The function returns `SYSTEM_DONE`, or it writes
16 bytes to the output and returns `SYSTEM_MORE`. `mod_abi::campaign::work`
reads and writes all of it.

The systems of all mods run in the stage `Stage::ModSystems`, in the load order
of the mods. The first call of a mod comes in the tick for which
`(tick + mod_index) % period` is 0, so that the systems of several mods do not
all start in the same tick. A game that is saved in the middle of a system's
work goes on with the same cursor.

### Characters of a mod (`kjk_actor_tick`)

The capability is `kjk.interact@1`, and `[wasm.actors]` names up to 8 components of the mod. The
host calls the function in every tick for the characters that have one of them. While no character
has one, the function does not run. The input is an `ActorsCtx` (24 bytes) and up to 64
`ActorRow`s (16 bytes each), sorted by the numbers of the characters.
`mod_abi::interact::actors` reads them. A character with two of the components has two rows.

The function runs on the host, in the stage `Stage::ModEvents` before the events, in real-time
combat and in Classic combat. It does not run while the game is paused. Each call has 100,000
units of fuel, and all mods together have 400,000 in a tick. `kjk_actor_tick` has no functions of
`kjk_sim`.

### Changing prices (`kjk_price_quote`)

The capability is `kjk.economy@1`. The host calls the function when a player
opens a store, when the store or the player has something new, and once a
second while the store is open. The input is a `PriceCtx` (48 bytes) and up to 64 `PriceRow`s
(48 bytes each). The output has a price for each row, as a `u32`. The host
fills it with 0 before the call, so the function has to write every price.
`mod_abi::campaign::prices` does this.

The mods work one after the other in the load order, and each one receives the
prices of the one before it. The player pays the price that the screen shows.
Each call has 250,000 units of fuel. When a call fails, its prices stay as they
were before it.

### Vehicles

The capability is `kjk.vehicle@1`, with the names of `mod_abi::vehicle`. All directions and
places are in metres along the axes of the vehicle, which point forward, to the left and up.

**`kjk_handling`** moves the vehicles with a handling model of the mod. The model has a section
`[vehicle.handling.<name>]` (`docs/modding-sdk/tier3-spec.md`, section "Vehicles").

- The host calls it once in each tick for each such vehicle. A player's own game calls it too, to
  predict the vehicle that the player steers. Therefore the function can use none of the functions
  for values, events or random numbers. It has only `mod_abi::vehicle::vehicle::cast`, which says
  what a ray or a sphere meets.
- The input is a `HandlingCtx` (208 bytes) and the numbers of the handling record, in the order of
  their keys in `mod.toml`. `mod_abi::vehicle::handling` reads both. `ctx.model` is
  `mod_abi::interop::method` of the model's name.
- The output is a `HandlingOut` (96 bytes). It has the acceleration, the change of the turning,
  whether the ground carries the vehicle, and 64 bytes that the next call gets back. These bytes
  are a part of the save.
- The host adds the gravity, moves the vehicle and stops it at walls. The rule
  `vehicles.limits.push_m_s2` limits the acceleration, the rule `vehicles.limits.spin_deg_s` limits
  the turning, and the other rules of `vehicles.limits` limit the speed. A number that is not finite
  counts as 0.
- A call has 50,000 units of fuel. `cast` costs 1,000. When a call fails, only the gravity and the
  walls act on the vehicle in this tick, and the 64 bytes stay as they were.
- The numbers of `[wasm].rules` are there. A row of `[wasm].rows` is NaN in this function, because
  the vehicles are loaded before the tables of the game.

**`kjk_on_craft_damage`** changes what a hit does to a vehicle. Only the host calls it, and only
for a vehicle that has a component of the mod.

- The input is a `CraftDamageCtx` (104 bytes) with the hit and with what it does by the rules of
  the engine and of the mods before this one. The output is a `CraftHarm` with the points of the
  shield, the points of the hull and the thousandths of the part. `mod_abi::vehicle::hit` reads and
  writes them.
- A hit can take nothing at all, but it cannot repair anything. It takes no more than there is.
- A mod is asked at most 32 times in a tick. All mods together have 400,000 units of fuel for the
  hits of a tick. Further hits do what the rules of the engine say.
- A call has 250,000 units of fuel, and the functions for values, components and events work. When
  a call fails, the host undoes what it did, and the hit does what it did before.

**`kjk_part_tick`** does the work of parts whose record names a function of the mod. The function
has a section `[vehicle.parts.<name>]` (`docs/modding-sdk/tier3-spec.md`, section "Parts with a
function"). Only the host calls it.

- The input is a `PartsCtx` (24 bytes) and up to 32 `PartRow`s (48 bytes each).
  `mod_abi::vehicle::parts` reads both. There is no output. `PartRow::hook` is
  `mod_abi::interop::method` of the name in `mod.toml`.
- A part has a turn every `every_ms` milliseconds, also when it is broken or switched off. The bits
  of `PartRow::state` say whether it works, whether its effect lasts, and whether the effect began
  or ended in this tick. A part whose effect began or ended comes before those that have an
  ordinary turn.
- A call has 250,000 units of fuel. All part functions of all mods together have 400,000 in a tick.
- When more than 32 parts have a turn in a tick, the host calls the function several times. When the
  fuel of the tick is used up, the other parts are left out. They have their next turn at the usual
  time. The log names the mod when this happens.
- When a call fails, the host undoes everything that it did.

**`kjk_pilot_plan`** says what AI pilots do next. It gets the pilots whose record names a planner of
the mod in the field `planner`. A planner has a section `[vehicle.planners.<name>]`
(`docs/modding-sdk/tier3-spec.md`, section "Functions for AI pilots, gunners and missiles"). Only
the host calls it.

- The input is a `PlansCtx` (24 bytes) and up to 32 `PlanRow`s (64 bytes each). A row has the
  vehicle, the order of the pilot, its squad leader, its present target, what is left of its hull,
  its strength and its last plan. The output is a `Plan` (24 bytes) for each row.
  `mod_abi::pilots::plans` reads and writes all of it.
- A pilot has a turn every `every_ms` milliseconds. A pilot who flees has turns as well, and a plan
  does not stop it from fleeing. There are no turns for a pilot who has surrendered, whose ship is
  docked or out of action, or whose ship a player steers or has given an order for the helm.
- The plan counts from the next tick on and until the next turn of the pilot. It is a part of the
  save.
- The pilot attacks the ship of `Plan::attack` also when it is no enemy, as long as its sensors
  find the ship.
- A call has 250,000 units of fuel. The planners and the part functions of all mods together have
  400,000 in a tick, and the part functions come first. A pilot who gets no turn because of this
  keeps its plan. The log names the mod.
- When a call fails, the host undoes everything that it did, and the pilots carry out their orders.
- A plan with an unknown number, or a plan to hold or to go to a place that is out of reach, makes
  the whole call fail too. The host undoes everything that the call changed, and every pilot of the
  call carries out its order instead.

**`kjk_pilot_decide`** says what an AI pilot does about a fight as a whole. It gets the pilots whose
record names a function of the list `[vehicle].choices` in the field `choices`.

- The input is a `ChoicesCtx` (8 bytes) and up to 64 `ChoiceRow`s (32 bytes each). A row has what is
  left of the hull, how strong the side of the pilot is, how fast its ship is, whether it has goods
  and whether somebody could help. The output is a number for each row. `mod_abi::pilots::choice`
  names these numbers. `BY_RECORD` leaves the decision to the numbers in the record of the pilot.
- In the game the host asks for each pilot who knows an enemy, once in as many ticks as the rule
  `vehicles.pilots.plan_ticks` says. It also asks in fights that no player sees. There the hull, the odds and the speed are rounded to 64ths,
  and the host asks again only when one of them has changed.
- When a call fails, the record of the pilot decides.

**`kjk_turret_choose`** picks the targets of AI gunners. It gets the gunners whose record names a
function of the list `[vehicle].gunners` in the field `policy`.

- The input is a `GunnersCtx` (8 bytes), up to 32 `GunnerRow`s (32 bytes each) and the enemies that
  each of them can hit, as `PreyRow`s (16 bytes each). A gunner has at most 64 enemies in its list,
  and these are the nearest ones. The output is the number of a vehicle for each gunner.
  `mod_abi::pilots::gunners` reads and writes all of it. With `None` the gunner holds its fire.
- A gunner who can hit nobody is not asked.
- A gunner cannot pick a vehicle that is not in its list. Such an answer counts as `None`.
- When a call fails, the gunner picks its target like a gunner with the policy `threat` of kjk.

**`kjk_missile_guide`** says where guided missiles turn. It gets the missiles whose guidance record
names a function of the list `[vehicle].guides` in the field `guide`.

- The input is a `GuidesCtx` (16 bytes) and up to 44 `GuideRow`s (72 bytes each). A row has the way
  to the target, the speed of the missile and of its target, and the age of the missile. The output
  is a `GuideWay` (16 bytes) for each row. `mod_abi::pilots::missiles` reads and writes all of it.
- The host calls it once in each tick, after the missiles have flown straight on for the time
  `straight_ms` of their record. It calls it several times when there are more than 44 missiles.
- The missile turns to the direction of the answer, but no faster than its record allows. With
  `GuideWay::lost()` it loses its target for good.
- The host does not check whether the seeker still sees the target. The function gets
  `seeker_deg` from the record and can check it. In this way a missile can climb first and turn
  to its target later.
- When a call fails, or when a direction is not finite, the missile flies as its record says.

These rules hold for `kjk_pilot_decide`, `kjk_turret_choose` and `kjk_missile_guide`.
- Only the host calls them.
- They cannot use any function of the host, because they may run for several cells at once. The
  same input has to give the same answer.
- A call has 100,000 units of fuel. The host calls the function again when there are more rows than
  one call can have.

#### Reading vehicles

These functions work in `kjk_part_tick`, `kjk_pilot_plan`, `kjk_on_event`, `kjk_on_action`,
`kjk_actor_tick`, `kjk_system_tick`, `kjk_on_time_advance`, `kjk_price_quote`, and in a service that
one of them asks. In every other hook they answer `SIM_ERR_UNAVAILABLE`.

| Function of `mod_abi::vehicle::vehicle` | What it does | Fuel |
|---|---|---|
| `list(after, out)` | The numbers of the vehicles, from the lowest one above `after` on. | 800, and 50 for each vehicle |
| `read(craft)` | The place, the speed, the hull, the shields, the sensors and the state of a vehicle, as `CraftFacts` (120 bytes). | 2,400 |
| `cargo(craft)` | The mass of its cargo in kilograms. | 50 |
| `parts(craft, first, out)` | Its parts, as `PartFacts` (40 bytes each). | 800, and 50 for each part |
| `seats(craft, first, out)` | Its seats and who sits there, as `SeatFacts` (24 bytes each). The last number is the skill of a crew member without a body. | 800, and 50 for each seat |
| `contacts(craft, first, out)` | What its sensors have found, as `ContactFacts` (56 bytes each). | 800, and 300 for each contact |

A mod spends fuel for all parts, seats and contacts that the vehicle has, also when `out` has room for only
some of them.

A vehicle keeps its number as long as it exists. Characters have numbers of the same kind, so an
event names both in the same way. The names of records, hardpoints and seats are the numbers that
`mod_abi::campaign::name_number` makes from the texts.

The list of the vehicles also has the objects in space. The state of an object has the bit
`craft_state::OBJECT`.

A contact that the sensors have only detected has the vehicle 0. The place of a contact is where
it is now, also when the sensors saw it for the last time a while ago. `age_ms` says how long ago
that was. `hull` and `strength` are 0 until the contact is identified. `strength` is the same number
as in a `PlanRow`, so a mod can compare two ships with it.

#### Changing vehicles

These functions ask for a change. The host carries it out at the end of the tick, and a change that
is not possible comes back as the event `change.refused`. A mod can ask for 64 changes in a tick.
Each of these calls costs 2,000 units of fuel. They work in the same hooks as the functions that
read, but not in `kjk_price_quote` and not in a service. In an action that runs while the game is
paused they answer
`SIM_ERR_PAUSED_FORBIDDEN`.

| Function of `mod_abi::vehicle::vehicle` | What it asks for |
|---|---|
| `change_stat(craft, key, stat, thousandths, for_ms)` | A number of the vehicle is higher or lower for some time. |
| `change_hull(craft, points)` | The hull gets points back or loses them. |
| `set_part(craft, hardpoint, integrity)` | A part is damaged or repaired. A whole part has 1,000. |
| `switch_part(craft, hardpoint, is_on)` | A part is switched on or off. |
| `refit_part(craft, hardpoint, part)` | A new part comes into a hardpoint, or the hardpoint is empty with 0. |
| `set_pilot(craft, pilot, faction)` | The vehicle gets another AI pilot, or loses it with 0. |
| `order(craft, order, target)`, `send(craft, order, place)` | The AI pilot follows, attacks, stays or goes to a place. With `order::THEN` the place comes after those that the vehicle was sent to before. |
| `send_along(craft, order, places)` | The AI pilot flies to several places, one after the other. The mod hears `vehicle.arrived` at each of them. At most 32 places can wait after the first one, and each place counts as one change. |
| `create(new)` | A new vehicle appears near a vehicle or a character. |
| `remove(craft)` | A vehicle or an object that this mod created disappears. With `remove_vehicles = true` under `[capabilities]` it can be any vehicle or object that nobody is in and that has no rooms. |
| `seat(who, craft, seat)`, `unseat(who)` | A character takes a seat, wherever in the area it is, or gets up. With `0` as `seat`, the character takes the first free seat that has no entry check. `seat` is refused when the vehicle has rooms of its own, and when the character sits in another vehicle. A character who gets up in a vehicle with rooms stands beside its seat. |
| `set_crew_skill(craft, seat, skill)` | The crew member without a body in the seat has this skill, from 0 to 255. -1 stands for what the record of the seat says. A seat without such a crew member gets one when it has guns that the pilot does not fire, or the channel `repair`. |
| `set_gunner(craft, seat, gunner)` | The gunner with this record fires the guns of the seat while no player does. 0 stands for what the record of the seat says. A seat without a crew member gets one. |
| `lock_seat(craft, seat, is_locked)` | A seat is locked or unlocked. Nobody can enter a locked seat. Whoever sits there stays. `SeatFacts::state` has the bit `seat_state::LOCKED` then. |
| `set_cargo(craft, kg)` | The cargo of the vehicle has this mass from now on, in kilograms, from 0 to 16,000,000. A heavier vehicle speeds up and brakes more slowly. |
| `dock(craft)`, `undock(craft)` | A ship docks at the port that is within its reach, or leaves its port. |

`kjk.space@1` is the import module `kjk_space_v1`. Its functions are in `mod_abi::space::space`.

- `ship(craft)` says where a ship is in the galaxy. The answer has the star system, the planet or
  the station whose space the ship is in, and the distance to it in kilometres. For a landed ship
  it has the landing place. It also says what kind of journey the ship is on, where the journey
  goes and how long the charge, the jump or the landing still takes. The names are numbers
  (`mod_abi::campaign::name_number`), and 0 stands for none. The answer is `None` when no such
  vehicle is there or when the game has no star systems. A call costs 800 units of fuel.
- `travel(craft, how, place)` starts a fast flight, a jump, a landing or a launch, and stops a
  fast flight. The rules are the same as for an order of a player (`docs/STAR-SYSTEMS.md`,
  section "How ships travel"). A call uses 2,000 units of fuel and counts toward the 64 change
  requests of the tick.
- `create_object(new)` asks for a new object in open space, such as a cargo capsule or a mine
  (`docs/VEHICLES.md`, section "Objects in space"). `NewObject` has the number of the record, the
  vehicle near which it appears, the place, the speed, the turn and how long it stays. With
  `stays_ms` 0 the record decides about the time. A call uses 2,000 units of fuel and counts toward
  the 64 change requests of the tick. A mod can create 16 objects in a tick. The rule
  `vehicles.orders.objects` says how many objects a cell can have before a mod is refused. The event `space.object.created` has the number of the new object and the `key` that
  the mod chose.

These rules hold for `change_stat`.
- The change is a number of thousandths from -1,000 to 9,000. A number at -1,000 is 0, and one at
  9,000 is ten times as large as usual.
- It lasts for at most an hour. The same `key` and `stat` take the place of the change before, so
  a mod can ask for more time again and again. 0 milliseconds end it.
- The changes of all mods for one number add up.
- A vehicle can have 64 changes. Each mod can have 8 of them, whatever the other mods do.
- The changes are a part of the save. Every player's game knows them, so the vehicle moves in the
  same way for everybody.
- `SPREAD` is how far the shots of the guns stray. It changes only guns whose record has
  `spread_deg`. The guns of kjk have none.

These rules hold for `create`.
- A mod can create 8 vehicles in a tick. The rule `vehicles.orders.crafts` says how many vehicles a
  cell can have before a mod is refused. The log then names the mod and the cell.
- Only a vehicle or a loadout that has a record can be created.
- In space the place is seen from the vehicle or the character `near`. When something is there
  already, the new ship appears higher. On a planet the vehicle stands on the ground, and it needs
  free ground there.
- The event `vehicle.created` has the number of the new vehicle and the `key` that the mod chose.

`samples/mods/podracer` has a handling model with two engines. Its module has 5 KiB.
`samples/mods/cloak` has a part that hides a ship. Its module has 2 KiB.
`samples/mods/customs` has a scanner that finds smuggled goods. Its module reads ships and what the
party carries, gives orders to AI pilots and asks for a trade. It has 8 KiB.

### Decisions about space

`kjk.space@1` also has seven hooks that take part in decisions of the engine. `mod_abi::providers`
has their inputs, their answers and functions that read and write them.
`docs/modding-sdk/tier3-spec.md`, section "Decisions about space", describes the table `[space]` with
the ways `replace`, `claim` and `modify`.

| Export | Input | Answer | When the host asks |
|---|---|---|---|
| `kjk_space_sensors` | `RowsCtx` (8 bytes), up to 51 `LookRow`s (72 bytes each) | A `Reading` (8 bytes) for each row | For each vehicle with sensors and everything within its reach, once in as many ticks as the rule `vehicles.pilots.plan_ticks` says |
| `kjk_space_detail` | `RowsCtx`, up to 146 `DetailRow`s (24 bytes each) | A rank (`f32`) for each row | In each tick of a cell that has more vehicles than the rule `vehicles.detail.crafts` says |
| `kjk_space_travel` | A `TravelRow` (128 bytes) | A `Way` (32 bytes) | Twice in each tick for a ship on a fast flight, once for each other question, and 100 to 300 times for a trip that the traffic plans |
| `kjk_space_prices` | `RowsCtx`, up to 68 `GoodRow`s (56 bytes each) | A price (`u32`) for each row | Once an hour of the galaxy for each market that somebody trades with |
| `kjk_space_trade` | `TraderCtx` (88 bytes), `PlaceRow`s and `ShelfRow`s (24 bytes each) | A `Deal` (24 bytes) | Each time a trader leaves a place |
| `kjk_space_encounter` | `VisitCtx` (48 bytes), up to 16 `GroupRow`s (72 bytes each) | A `Visited` (16 bytes) and up to 16 `GroupRow`s | When a player comes to a point of interest whose ships are not there yet |
| `kjk_space_generate` | `SectorCtx` (48 bytes) | A `SectorPart` (24 bytes) and up to 4,000 bytes of text | Once for each sector of a galaxy that somebody was in, when the star systems of a game are made |

- The result so far is a part of each row. An answer that repeats it changes nothing.
- The functions have no host functions, as `kjk_pilot_decide`. A call has 100,000 units of fuel, and
  one of `kjk_space_generate` has 1,000,000.
- When there are more rows than a call can have, there are several calls.
- All mods with `kjk_space_sensors` together get at most 2,048 rows in a tick of a cell, divided
  equally among them. The looks of vehicles with a player on board come first, then those at
  the nearest vehicles.
- All mods with `kjk_space_detail` together get at most 1,168 rows in a tick of a cell, also
  divided equally among them. The nearest vehicles come first.
- The rows that a mod does not get keep the result so far, and `mods costs` counts them.
- A call that fails and an answer that is not possible leave the result so far. For the functions
  with rows this holds for all rows of the call.
- A question about travel says in `TravelRow::what` what it is about. `mod_abi::providers::travel`
  names the eight questions and the fields of the answer that count for each. A charge can take an
  hour and a jump 30 days. A jump can have 100 stages.
- The traffic keeps the trips that it planned for an hour of the galaxy. A new trip through a module
  takes about a millisecond.
- A trader sees the places that fit into the input. When there are too many, the farthest ones are
  left out. A price is at most 1,000,000,000.
- `kjk_space_encounter` can keep the ships, say that nobody is there, name another record of the kind
  `encounter`, or answer with groups of its own. A mod sees the first 16 groups.
- A text of `kjk_space_generate` may need 64 calls. `SectorCtx::cursor` has what the call before
  kept. The texts of all calls are read as one file. The records may have the kinds of
  `docs/STAR-SYSTEMS.md` and no others.
- The decisions need no memory in a snapshot, and clients never ask a mod about them. What came out of
  them is in the snapshot as without a mod.

Native crates have the same decisions as traits. These are `vehicle_api::{SensorChange, DetailChange}`
and `space_api::{TravelChange, EconomyChange, EncounterChange, SystemGenerator}`, and
`vehicle_api::Provided` says in which way the crate takes part.

### What each mod costs

A meter counts the calls, the fuel, the time and the failed calls of each
mod. `SimWorld::mod_costs` gives the numbers, together with the events that
the mod received and lost. The simulation never reads them, so they cannot
change a result. The console command `mods costs` shows them, and
`kjk playthrough --mod FOLDER` writes them into `facts.json`.

## The adapters

Each hook has an adapter in `crates/wasm_host/src`, for example
`WasmDamageHook`, `WasmStatusEffect`, `WasmMotionHook`, `WasmCombatTick` and
`WasmParts`. An adapter keeps a `GuestHandle` and implements one hook trait.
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

The guests of `phase2a3_wasm_host`:
- `doubler` offers the hooks for damage, lasting effects, Force powers,
  enemy tactics and lightsaber moves. Each doubles a number of its input or its
  output. Its status hook also writes over each entry's bearer and
  reserved number, which the host ignores. Its tactic hook bids scores
  above 1000, which the host lowers.
- `counter` adds 1 to a counter in a `static` on every call.
- `spin` loops forever in its damage hook, and returns the status 3 from its
  lightsaber move hook and its status hook.
- `trig` calls the three trig imports, does float math with `+ - * /`, and
  makes a NaN by dividing 0 by 0. It writes the bits of every result.
- `tally` has a small status hook. The timing test
  `phase2a3_wasm_timing` compares it with a native hook that does the same.

The other guests in the folder use the functions of one or more
capabilities. The checks of the session layer and of the vehicles run them.
The first lines of each guest's `src/lib.rs` name its check.

The test pins the BLAKE3 digest of the outputs and the fuel of 27 fixed
calls of `doubler`, `counter` and `trig`, and the digest of the five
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
mod, ABI layout, handshake, notice, view WASM, and sample view mod
tests when `crates/wasm_host`,
`crates/mod_abi`, `crates/sim_core`, the sample mod crates, sim hook and
notice sources, `crates/record/src/manifest.rs`, `crates/session/src/mod_hooks.rs`,
these tests, the manifest of `approved_tests`, `crates/collision/src/trig.rs`,
`rust-toolchain.toml`, `Cargo.lock`, or the workflow change. The first lines
of the workflow have the whole list. On a pull request the tests run on
Linux with an x86-64 processor. On `main`, and on a pull request with the
label `cross-os`, they also run on Linux with an ARM processor, on Windows
and on macOS. The timing test runs only when somebody starts the workflow by
hand with the option `timing`. The same
workflow also runs the checks of events, values and services
(`session::interop_probes`) with the two bounty samples and the guest
`relay`, and the checks of tables, systems, trades and prices
(`session::campaign_probes`, `sim_probes::mod_probes`) with the sample Dynamic Economy
and the guest `broker`. It compares what they say and the hashes of the runs. The `ci`
workflow runs the non-WASM tests (`phase2a3_mod_abi_layout`,
`phase3_handshake`, `phase3_net_notices`, `phase3_ui_data_bus`, and
`phase3_ui_tokens_vfs`), which need no Wasmtime, and its clippy job checks
`wasm_host`. Each system writes its digests to a file. When all four systems
ran, the last job compares their files.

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
This section describes View ABI v1. The section "View ABI v2, v3 and v4" below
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
warns on profile checks when a subscribed mod is missing or has no code that
sends notices, which is a `[wasm]`, `[sim]` or `[scripts]` section.

### Exports, imports, and hostcalls

Required exports are `memory`, `kjk_view_abi_version() -> i32`,
`kjk_view_init()`, and `kjk_view_frame()`. Allowed imports are the `"kjk"`
trig functions, the functions for vehicles and star systems (section "Drawing
vehicles and star systems"), the functions for screens and tables (section
"Screens and tables of a drawing module"), and these `"kjk_view"` hostcalls:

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
- `UiDataBus` (256 distinct keys per mod; 128-byte UTF-8 text cap; per-frame
  writes coalesced in a map keyed by bus key):
  - `bus_set_bool`, `bus_set_i64`, `bus_set_f32`, `bus_set_ratio`,
    `bus_set_str`, `bus_set_color`, and `bus_remove(key_ptr, key_len) -> i32`.
  - Every key is automatically prefixed as `mod:<mod_id>:<key>`.
  - `bus_remove` deletes a key written by the mod and frees its slot in the
    256-key limit. View ABI v1 has no icon or position values. View ABI v3
    adds them (section "The UI data bus, version 2").
- Actions:
  - `send_mod_input(target_idx, input_id_ptr, input_id_len, payload_ptr, payload_len) -> i32`:
    sends a declared `Action` input to `targets[target_idx]` with up to 64
    payload bytes, limited to 4 actions per simulation tick (not per rendered
    frame).
- Camera:
  - `set_camera_additive` and `set_camera_override`: both limit the camera
    position to 5 m from the stock camera position and trace it against solid
    walls. While the switchable `[sim]` mode of the module's own mod is on,
    `set_camera_override` can put the camera up to 12 m from the player's
    character instead. FOV delta is clamped to `-30..=+35`, override FOV to `20..=120`, and
    blend to `0..=1`. The player's `Aim` ray is recomputed from the final
    placed camera. Mod camera commands are ignored during conversations,
    cutscenes, fixed script cameras, spectating another player, and photo mode.

### Drawing vehicles and star systems

The capability `kjk.view_vehicle@1` is for drawing modules. They can draw scanners, navigation maps
and marks for ships with it. The manifest names it under `[requires] interfaces`, and the structs are
in `mod_abi::view_vehicle`. The functions work only in `kjk_view_frame`.

| Function of `mod_abi::view_vehicle::view_vehicle` | What it does | Fuel |
|---|---|---|
| `seat()` | The seat of the player, as `ViewSeat` (64 bytes): the vehicle, what the seat controls, the target of the missiles, the range of the sensors, the speed and the power levels. It is `None` for a character on foot. | 20 |
| `crafts(first, out)` | The vehicles that the player knows of, as `ViewCraft` (88 bytes each). The player's own vehicle comes first, and the others follow with rising distance. | 50, and 22 for each vehicle |
| `craft(craft)` | One of these vehicles. | 20 |
| `parts(first, out)` | The parts of the player's vehicle, as `PartFacts` (40 bytes each). | 50, and 10 for each part |
| `space()` | The star system of the player, the nearest place, the journey and the time of the galaxy, as `ViewSpace` (88 bytes). | 20 |
| `places(system, first, out)` | The stars, planets, moons, stations and points of interest in a star system, as `ViewPlace` (64 bytes each). With 0 these are the star systems of the galaxy. | 50, and 16 for each place |
| `lanes(system, first, out)` | The ways from a star system to others, as `ViewLane` (32 bytes each). With 0 these are all of the galaxy. | 50, and 8 for each way |
| `name(number, out)` | The name of a vehicle, a part, a star system, a place or a lane in the language of the player. | 50 |
| `camera(camera)` | Puts the camera at a place beside the player's vehicle for this frame. | 20 |

The list has only what the player may know, as on the usual display.

- A ship that the sensors have only detected has a place and a speed. Its record, its hull and its
  shields are 0. The state does not say that it is an enemy.
- When the ship is identified, its record, how it is turned, its hull, its shields and whether it is
  an enemy come in addition.
- When the ship is scanned, the state also says whether it has cargo.
- An object in space, such as a mine, is in the list too. When it is identified, its state has the bit
  `view_craft::OBJECT`.
- The player's own vehicle and the ships of the player's squad are always known completely.
- A character on foot, and one in a vehicle without sensors, knows each vehicle within 10,000 m as if
  it was identified.
- In co-op the host tells each player only what the sensors of that player's vehicle have found.

A component of a mod with `sync = "all_peers"` can also be on a vehicle. `read_component_batch` returns
the rows of the vehicles that the player knows of.

The camera is at most 4 times `ViewCraft::reach_m` away from the middle of the vehicle, and 12 m are
always allowed. `reach_m` is how far the hull reaches from its middle. The host keeps the camera out of walls. The last mod that asks for a camera counts. The field
of view is between 10 and 130 degrees, and 0 stands for the usual one.

A game that is played alone does not know where an area is in its star system. `space()` then names
only the planet. The time of the galaxy is 0 there, so the planets stand still.

`samples/mods/customs/view_wasm` is a scanner that lists the ships around.

### Screens and tables of a drawing module

A drawing module with the capability `kjk.view_tables@1` can open the screens of its mod and fill
tables on them. `docs/modding-sdk/screens.md`, section "Screens in a view module", describes the
functions of `mod_abi::screens::view_screens`. They work only in `kjk_view_frame`. Opening a screen
and reading the open screen or a table state each use 50 units of fuel. Closing a screen and
changing a table each use 20 units of fuel. A table of a drawing module can have at most 4,096 rows
(`MOST_VIEW_TABLE_ROWS`), and a module can make at most 1,024 changes to its tables in a frame.

### Isolation, session resets, and fault recovery

View guests keep a live `Store` across frames, allow non-exported mutable
globals and linear memory growth up to 16 MiB (256 pages via `ResourceLimiter`),
and debit fuel inside every `"kjk_view"` hostcall (`50 + bytes/4` on batch
reads, `20` on single reads and outputs, `250` on `has_los` and
`pick_world_at_cursor`, `50` and `20` for each event on `read_ui_events`).
`kjk_view_init` has 10,000,000 units of fuel (`VIEW_INIT_FUEL`), and each call
of `kjk_view_frame` has 2,000,000 (`VIEW_FRAME_FUEL`). On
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
and change it only by emitting commands. `kjk_on_action` of a module with
version 7 can use these imports too. The imports are these:

- `list_active_combatants`, `list_active_combatants_from`,
  `read_actor_summary`, `read_combat_sheet`, `has_feat`, `has_power` and
  `query_inventory_consumables` read characters, their sheets and their
  items. `list_active_combatants_from` begins with the combatant at the
  position `start` of the list and returns how many combatants there are in
  all, so a module can read a long list in parts. A combatant's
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
- `may_command(actor)` returns 1 when the calling seat may command `actor`,
  and 0 otherwise (section "Co-op pauses and mode switches").
- `emit_sim_cmd` asks the host to carry out a command (below).

Each read costs 25 units of fuel (`FUEL_SIM_QUERY`). A read of a sheet or
of an inventory costs 100 (`FUEL_SIM_SHEET_QUERY`), a line of sight costs
75 (`FUEL_SIM_LOS_QUERY`), and each command costs 50 (`FUEL_SIM_CMD`). An
import that fails returns a negative code: -1 when the data is not
available, -2 when the id names nothing, -3 for a bad pointer, -4 when the
mod may not do this, -5 when a limit is reached, -6 for a command the host
refuses, and -7 for a command that may not run while the game is paused.

`emit_sim_cmd` takes one of 18 commands (`mod_abi::sim_v7::sim_cmd`). One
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
| 16 | `REQUEST_PAUSE` | Pauses the game (section "Co-op pauses and mode switches"). |
| 17 | `EMIT_MOD_NOTICE` | Sends a notice to the mod's view module (section "Discrete mod notices (ABI v4)"). |
| 18 | `LAY_MINE` | Makes a character lay a mine from the inventory at its feet. With `lay_mine_flags::AT_POINT` the mine lies at `point_m` instead. |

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
  player made over the mod's layout controls. The host keeps at most 16 of
  them for a frame.
- `pick_world_at_cursor` finds the character or the point of the level
  under the cursor. It reaches at most 128 m, and a module can call it 4
  times in a frame.
- `project_world_to_screen` turns a point of the level into a point on
  the screen. A module can call it 64 times in a frame.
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
  cursor does. The rule `targeting.classic.head_reach` says how near the
  cursor that point must be, as a fraction of the window's diagonal. The
  object must be in front of the camera, in sight of the camera, and within
  the selection range of the player's character. The rules
  `targeting.classic.keep_hostile_m`, `targeting.classic.keep_other_m` and
  `targeting.classic.keep_other_m_tsl` say how far that range goes. The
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
  seat in bits `0..=7`, bit 8 when set, and bit 9 while paused. Bit 10 says that
  the seat of a vehicle stands behind the payload.
