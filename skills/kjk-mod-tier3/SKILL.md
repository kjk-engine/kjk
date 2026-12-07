---
name: kjk-mod-tier3
description: Author, build, and verify Tier-3 kjk mods, which add a WebAssembly module with sim hooks (damage, status, power, enemy tactic, lightsaber move) to a Tier-1 mod through a `[wasm]` section in mod.toml.
---

# kjk Tier-3 Mod Authoring Workflow

Follow this workflow when a mod needs code: a rule that no rule number or record can express. A Tier-3 mod is a Tier-1 mod with a WebAssembly module. Use the `kjk-mod-tier1` skill for the mod's rules, records, text and override files. The full reference is `docs/modding-sdk/tier3-spec.md`, and the host's rules are in `docs/WASM.md`.

## Hard Rules

1. **Depend only on `mod_abi`.** The module's crate in `wasm/` depends on `crates/mod_abi` and on nothing else of kjk. Its value types are the hooks' inputs and outputs.
2. **Keep the build settings of the sample.** `wasm/Cargo.toml` has its own `[workspace]`, `crate-type = ["cdylib"]`, and `panic = "abort"`, `opt-level = "s"`, `lto = true`, `codegen-units = 1`, `strip = true` in `[profile.release]`. Copy `samples/mods/sith-bleed/wasm/.cargo/config.toml` for the link options and `samples/mods/sith-bleed/wasm/rust-toolchain.toml` for the Rust version. Without `strip = true` the same source built in two folders makes two different modules, and co-op peers refuse each other.
3. **Never write a row number into the code.** Ask for it in `[wasm].rows` (`"spells.MY_LABEL"`) and read it in `init_post_load`. Ask for tuning numbers in `[wasm].rules` and define them in `rules/*.toml` under `[mods.<mod id>]`.
4. **Keep no state between calls.** The host puts the module's memory back before every call. Only what `init_post_load` wrote stays.
5. **Use no floats from outside.** Import only the trig functions of `mod_abi::wasm::host`. Do not recurse deeply.
6. **Never commit a `.wasm` file to kjk's repository.** The repository keeps the source. A mod shared with players carries its built module.

## Step-by-Step Authoring Loop

1. **Start from the sample.** Copy `samples/mods/sith-bleed` and change the ID, the records and the code. Its `wasm/src/lib.rs` is a complete damage hook of 80 lines.

2. **Declare the module in `mod.toml`:**
   ```toml
   [capabilities]
   wasm = true

   [wasm]
   module = "my_mod.wasm"
   rules = ["bonus"]
   rows = ["spells.MY_POWER"]

   [wasm.hooks]
   kjk_on_damage = 0
   ```
   List only the functions the module exports: `kjk_on_damage`, `kjk_tick`, `kjk_apply`, `kjk_score`, `kjk_eval_move`. A lower priority runs first.

3. **Write the module.** Call `mod_abi::export_io_buffer!()` once. In `init_post_load`, read `kjk_init_numbers()` in the order of `rules` then `rows`, and store them in statics. Treat NaN as "not found". Each hook function reads its input at `input` and changes its output at `output` in place, then returns 0.

4. **Build it:**
   ```sh
   rustup target add wasm32-unknown-unknown
   kjk mod build ./mods/my_mod
   ```
   The command prints the module's size and BLAKE3 hash.

5. **Check it:**
   ```sh
   kjk mod check ./mods/my_mod --strict
   kjk mod check ./profiles/dev.toml --strict
   ```
   The check validates the module and confirms that it exports every hook function `[wasm.hooks]` lists.

6. **Verify in the sim.** Load the mod through a profile and step a scene. The probe group `kjk sim probes --only "sith bleed"` is the model: it builds the module in a scratch copy, loads it through the profile, and compares the end hash of a scene run with the module's hook against the same scene run with a native copy of the hook. A mod's own check should do the same for its hook.

7. **Check co-op and replays.** Two peers need the same module bytes. A recording made with the profile replays only with the same profile:
   ```sh
   kjk sim replay ./recording.kjkr --profile ./profiles/dev.toml
   ```
