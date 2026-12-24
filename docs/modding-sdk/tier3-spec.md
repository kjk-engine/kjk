# Tier-3 mods: code in WebAssembly

A Tier-3 mod is a Tier-1 mod (`tier1-spec.md`) that also brings code. The
code is a WebAssembly module that offers one or more of the sim's hooks,
hears the events of the game, or answers the questions of other mods. The
game runs the module inside the sim, on every co-op peer and in every replay,
and gets the same result on Windows, macOS and Linux. Three of the functions
run only on the host, `kjk_on_event`, `kjk_service_call` and
`kjk_on_save_upgrade`.

This file says what a mod must contain and what the game does with it.
`docs/WASM.md` says what a module may do, how the host calls it, and what
happens when it faults. The sample mod Sith Bleed
(`samples/mods/sith-bleed`) is a complete Tier-3 mod.

## The mod's folder

| Path | What it is |
|---|---|
| `mod.toml` | The manifest, with `capabilities.wasm = true` and a `[wasm]` section. |
| `wasm/` | The module's Rust crate. It is a cargo workspace of its own. |
| `wasm/Cargo.toml` | The crate's manifest. It depends on `mod_abi` and on nothing else of kjk. |
| `wasm/Cargo.lock` | The crate's lock file, so that two builds use the same crates. |
| `wasm/.cargo/config.toml` | The link options every module needs (`docs/WASM.md`). |
| `wasm/rust-toolchain.toml` | The Rust version the module is built with, and the target `wasm32-unknown-unknown`. Two builds with the same version make the same bytes. |
| `wasm/src/lib.rs` | The module's code. |
| The module file, for example `sith_bleed.wasm` | The built module. `kjk mod build` writes it. A mod that is shared carries it, so that players do not need Rust. |

The rest of the folder is a Tier-1 mod: `rules/`, `records/`, `text/`,
`override/` and `styles/`.

## The `[wasm]` section

```toml
[mod]
id = "sith-bleed"
name = "Sith Bleed"
version = "0.1.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
rules = true
records = true
wasm = true

[wasm]
module = "sith_bleed.wasm"
rules = ["saber_bonus"]
rows = ["spells.SITH_BLEED"]

[wasm.hooks]
kjk_on_damage = 0
```

| Key | Type | Meaning |
|---|---|---|
| `module` | string | The module's file. It must end in `.wasm` and lie inside the mod's folder: no `..`, no absolute path. |
| `rules` | list of strings | Names of the mod's own rule numbers, `mods.<mod id>.<name>` in the rule book. The module gets each number when it loads. Optional. |
| `rows` | list of strings | Rows of the merged tables, each written as the table's name and the row's label, as `spells.SITH_BLEED`. The module gets each row's number when it loads. Optional. |
| `[wasm.hooks]` | table | Each hook function the module offers, with its priority as an integer. It must list at least one function. |

The hook functions are these:

| Function | Hook | What it may change |
|---|---|---|
| `kjk_on_damage` | damage | The damage of each hit, and a lasting effect to put on the target. |
| `kjk_tick` | status | What a lasting effect does to its bearer in each step. |
| `kjk_apply` | power | What a Force power does to the characters it catches, as up to 8 commands. |
| `kjk_score` | enemy tactic | Bids for the power an enemy casts. |
| `kjk_eval_move` | lightsaber move | The damage, the swing time and the block cost of a lightsaber move (also reads the mod's own held input bits in `MoveActor::inputs`). |
| `kjk_on_action` | mod action | Handles an `Action::Mod` declared in `[inputs.<id>]`, returning up to 8 `EffectCmd`s. |
| `kjk_component_tick` | component tick | Runs once per step on the host for each declared component table that has rows; may mutate rows, remove them (`COMP_FLAG_REMOVE`), and return vitality/Force `StatDelta`s. |
| `kjk_combat_tick` | combat tick | Runs once per step on the host while the game is running. It reads characters through the `"kjk_sim"` imports and sends commands such as blows, paired combat exchanges, walks and Force Leaps. Sim ABI v7 only. |
| `kjk_on_mode_change` | mode change | Runs on the host when a player turns the mod's switchable `[sim]` mode on or off. Sim ABI v7 only. |
| `kjk_on_event` | event | Runs on the host when an event of `[events.subscribe]` happens, for example when a creature dies. It can keep values in the save and send events of its own (`docs/WASM.md`, "Values, events and services"). |
| `kjk_service_call` | service | Runs on the host when another mod asks an interface of `[[provides]]` something. It can only read. |
| `kjk_on_save_upgrade` | save upgrade | Runs on the host when a save of an older `[mod].schema_version` is loaded. |

Every module must also export `kjk_abi_version() -> u32`. The game runs
modules that return any version from 3 (`mod_abi::wasm::ABI_VERSION_V3`)
to 7 (`mod_abi::wasm::ABI_VERSION`). `mod_abi::export_io_buffer!()`
provides `ABI_VERSION` automatically. A module that returns another
version is refused with `"rebuild this mod with the current kjk"`. The two
hooks of version 7 work together with a mod's `[sim]` section, which needs
`engine_api = "0.3"` (`docs/MODS.md`). `kjk_on_mode_change` runs only for a
mod whose `[sim]` section is switchable. `docs/WASM.md`, section "Engine API 0.3", describes
them, their imports and their commands.

A mod is a Tier-3 mod because it has a `[wasm]` section. `[mod].tier` stays 1 or is left out, because 1 is the only value `mod.toml` v0.1 accepts.

`capabilities.wasm = true` and the `[wasm]` section go together. A manifest
with one and not the other is refused. `rules` and `rows` together may name
at most 64 numbers. `module` is a path inside the mod's folder that ends in
`.wasm`. A path with `..`, a `\` or a `:` (a drive letter such as `C:`) is
refused on every system. The module file may be at most 8 MiB, and the game
does not read a module whose real path, after links are followed, is
outside the mod's folder. A mod's ID is at most 64 bytes long.

## The order of hooks

Each hook runs in the order of its key. A key is the priority from
`[wasm.hooks]`, then the mod's position in the profile's load order, then
the hook's entry within the mod. A hook with a lower priority runs first.
Of two hooks with the same priority, the hook of the mod loaded first runs
first. Every damage hook of one hit fills in the same value, one after the
other, so a later hook sees what an earlier one did.

The load order is the order in which the profile merges its mods: the
solved dependency order, with the order of the profile's layers as the tie
breaker (`tier1-spec.md`). A mod's lightsaber styles are ordered by the
same position.

## The init numbers

The host writes the numbers that `rules` and `rows` name into the module's
I/O buffer before it runs the module's `init_post_load`. The rule numbers
come first, in the order of `rules`, then the row numbers, in the order of
`rows`. A rule or a row that is not there is NaN, and `kjk mod check`
fails on it. `docs/WASM.md`, section
"Init numbers", gives the layout.

The module copies the numbers into its own statics in `init_post_load`.
The host saves the module's memory after `init_post_load` and puts it back
before every call, so the statics keep these values in every call and
nothing else the module writes outlives a call.

A row number is not fixed. A mod that adds rows to a table moves the rows
of every mod loaded after it. A module that needs its power's row asks for
it in `rows` instead of writing the number into its code.

## Building and checking

```sh
# Build the module from wasm/, check it, and write it to the file
# [wasm].module names.
kjk mod build ./mods/sith-bleed

# Check the manifest, the rules, the records and the module.
kjk mod check ./mods/sith-bleed --strict
```

`kjk mod build` needs Rust and its target `wasm32-unknown-unknown`
(`rustup target add wasm32-unknown-unknown`). It builds into a folder
outside the mod's folder, so that the build's files do not become part of
the mod. It checks the module before it writes it, so a module that fails
the check is not written. It makes the folders of a module path such as
`out/bleed.wasm`. It prints the module's size and its BLAKE3 hash.

`kjk mod check` validates the module and checks that it exports every
function `[wasm.hooks]` lists. Each key of `rules` must be a number that the
mod's rule files set, and each label of `rows` must be in the merged table
when a game install is found. When the module's file is not there and the
mod has a `wasm/` crate, the check builds the crate outside the mod's
folder and checks the result.

## What the game compares

- Two co-op peers must have the same bytes of every sim `[wasm]` module.
  The profile's simulation digest hashes simulation-affecting files across
  each mod's folder, and the `[wasm]` modules of all sim mods are also
  compared together. Presentation-only files and `[view_wasm]` modules do
  not change the join digest. A peer with another build of a sim mod's
  module cannot join. The message says that the WASM code of the profile's
  mods differs, and it does not name the mod.
- A recording names the digest of the profile it was made with. A replay
  needs a level built with the same profile. `kjk sim replay --profile
  <file>` replays with a profile.
- A save does not name the profile. A save made with a Tier-3 mod loads
  without it: any saved mod component sections whose mod, component, size, or
  sync rule no longer match the current profile are cleared with a warning
  naming the mod, and the game goes on without the mod's hooks.

## Mod components

A Tier-3 mod can store custom per-entity state in `[components.<id>]` tables
(requiring `capabilities.components = true`), with either `size = 1..=64` or
`max = 1..=512` and `sync = "all_peers"` or `"authority_only"`.

- `mod_abi` provides `damage_comp`, `push_damage_comp_write`, and little-endian
  helpers (`read_u32_le`, `write_u32_le`, `read_i32_le`, `write_i32_le`,
  `read_u64_le`, `write_u64_le`) for reading and writing fixed-width rows.
- `kjk_component_tick` ticks each non-empty table once per step on the host,
  returning updated/removed rows and per-row `StatDelta`s applied through the
  same vitality/Force point clamping path as `StatusEffect`.
- `kjk_eval_move` also runs during client prediction and therefore sees only
  `all_peers` component rows; `authority_only` rows never leave the host.

## Builds of kjk

The release builds of kjk run Tier-3 mods. A build made without the cargo
feature `wasm-mods` refuses a profile with a Tier-3 mod, and `kjk mod check`
refuses such a mod. The message names the mod and the feature.

## Writing the module

A module in Rust:

- is a `cdylib` crate with `#![no_std]`;
- builds with `panic = "abort"`, `opt-level = "s"`, `lto = true`,
  `codegen-units = 1` and `strip = true` in `[profile.release]`;
- defines a panic handler that runs `core::arch::wasm32::unreachable()`;
- calls `mod_abi::export_io_buffer!()` once, which defines the I/O buffer,
  the export `io_buffer` and the function `kjk_init_numbers()`;
- exports `init_post_load` and each hook function with
  `#[unsafe(no_mangle)] pub extern "C"`.

`samples/mods/sith-bleed/wasm/src/lib.rs` is a module of 178 lines that
does all of this. A sim module must not keep state between calls, must not
recurse deeply, and may import only the functions that `docs/WASM.md` names.
`samples/mods/bounty-prices/wasm/src/lib.rs` is a smaller module, which hears
events and answers other mods.

## Client-side presentation modules

A mod with `capabilities.view_wasm = true` and a `[view_wasm]` section runs a
stateful client-side WASM module (View ABI v1 to v3, `docs/WASM.md`) that
can read frame snapshots, subscribed `all_peers` components, and reliable
`ModNotice` events, and emit `UiDataBus` values, VFX, audio, declared
`send_mod_input` actions, and clamped camera poses without affecting co-op join
digests. `samples/mods/sith-bleed-hud` is a complete client-only companion mod
pairing `[view_wasm]` with `ui/tokens.json` and `ui/mipc28x6.toml`.

```toml
[capabilities]
ui = true
view_wasm = true

[view_wasm]
module = "sith_bleed_hud.wasm"
priority = 0
components = ["sith-bleed:bleed"]
targets = []
notices = []
```
