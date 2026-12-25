# KJK Mod Authoring Skill — Tier 3 Client View WASM (`[view_wasm]`)

Use this skill when building **client-only presentation mods** in Rust targeting `wasm32-unknown-unknown` (custom HUD overlays, target lock-on reticles, camera offsets/shake, mod audio clips, and view-triggered actions).

## 1. Zero-Dependency `#![no_std]` View SDK (`mod_abi::view_sdk`)
- Depend on `mod_abi` (`default-features = false`) and use `mod_abi::view_sdk::*` (`HudCanvas`, `CameraCmd`, `ViewInput`, `ViewEntityReader`, `ActionTrigger`).
- Declare `[capabilities] view_wasm = true` (and `view_look_steer = true` only if calling `set_look_steer`, which is automatically disabled during `FriendlyFire::Full` or `!allow_client_mods`).
- Subscribe only to the exact `all_peers` components (`[view_wasm].components`), notices (`[view_wasm].notices`), and target sim actions (`[view_wasm].targets`) you need.

## 2. Client-Only Purity & Gamepad Bindings
- A pure `[view_wasm]` + `ui/` mod is classified as `ClientOnly` and never changes the co-op simulation handshake digest or triggers save-load warnings.
- Declare client view inputs in `[inputs.<id>]` with `kind = "view"` and optional `default_gamepad = "RightStickPress"` (persisted under `modpad.<mod>.<input>`).
- Add `channel = "sensors"` to a view input that works only in a vehicle seat with that channel (`docs/MODS.md`, "Keys for a seat in a vehicle").
- Hybrid mods shipping both `wasm/` and `view_wasm/` build both targets in a single `kjk mod build <dir>` invocation.

## 3. Build, Verify & Benchmark
```bash
kjk mod build ./my-view-mod
kjk mod check ./my-view-mod --json
kjk mod test ./my-view-mod --verify-view --json
kjk mod bench ./my-view-mod --json
kjk mod pack ./my-view-mod --compression lz4 --key ./signing.key.toml
```

## 4. View ABI v3 and the UI Data Bus v2 (frozen with engine API 0.3)
- A module returns 1, 2 or 3 from `kjk_view_abi_version()`. The host refuses a module that imports a hostcall newer than the version it returns.
- View ABI v3 adds `set_cursor_mode`, `read_pointer_state`, `read_ui_events`, `pick_world_at_cursor`, `project_world_to_screen`, `bus_set_icon` and `bus_set_pos`.
- The bus has two new kinds of value. An `Icon` value names a picture for a control with `bind_icon`. A `Vec2` value is a screen point with a shown flag for a control with `bind_pos`.
- Layout files gain `unhide`, `when_mode_active`, `on_right_click`, `on_wheel_up` and `on_wheel_down` (`docs/UI-LAYOUTS.md`).
- `[requires] interfaces = ["kjk.view_vehicle@1"]` lets a module read the player's vehicle, the contacts of its sensors and the star systems, and put the camera beside the vehicle (`mod_abi::view_vehicle`, `docs/WASM.md`, section "Drawing vehicles and star systems"). It works with every version of the View ABI. `samples/mods/customs/view_wasm` is an example.
- A control with `when_mode_active = true` is drawn and clickable only while its mod's switchable `[sim]` mode is on.
