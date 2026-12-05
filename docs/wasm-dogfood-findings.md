# Spike #8 Findings: Real KJK WASM Subsystem, Mechanical Dirty-Page Reset, Composable Mods, and 3-OS CI

- **Branch:** `spike/wasm-dogfood-ci` (off `origin/main` `b1e9bd1c3`)
- **Local Host / Toolchain:** `macos/aarch64`, Rust `1.98.1` (`--release`), `wasmtime = 29.0.1` (`cranelift`, `component-model`, `pooling-allocator`), `wit-bindgen = 0.57.1`, `wit-component = 0.247.0`, `wasmparser = 0.247.0`, `wasm-encoder = 0.247.0`, `blake3 = 1.8.9`
- **Subsystem Ported:** Real KJK Force-effect & combat modifier pipeline from [`crates/sim/src/combat/effects.rs`](../crates/sim/src/combat/effects.rs), [`crates/sim/src/combat/damage.rs`](../crates/sim/src/combat/damage.rs), [`crates/sim/src/combat/sheet.rs`](../crates/sim/src/combat/sheet.rs), and [`crates/sim/src/combat/force.rs`](../crates/sim/src/combat/force.rs):
  - Speed defense (`[2, 4, 4]`) & extra attacks (`[0, 1, 2]` × `50%` via `extra_attack_damage`)
  - Protect defense & saves (`[2, 4, 6]`)
  - Valor (`[2, 3, 5]` STR/DEX/CON & saves) with `PARTY_REACH` (`20.0 m / 0.0254`) aura propagation + `constitution_moved` max-HP tracking
  - Energy Resistance (`15` vs Cold/Electrical/Fire/Sonic) + `Guards::take` / `Guards::weakest`
  - Slow (`-2` defence/Reflex/attack), Affliction & Plague (`SAP_MOST = [7, 12]`, `SAP_EVERY_MS = [3000, 1000]`, `SLOWED_SPEED = 0.5`), and poison immunity (`Valor >= 2` or `Improved Energy Resistance`)
  - Whirlwind Force Reflex save (`DC = 5 + level + WIS + CHA + Force Focus`) + `level / 3` damage
  - Damage margin (`margin`), cadence pacing (`pace`), and host-imported `collision::trig::{sin_cos_deg, atan2_deg}` steering
- **Packed ABI:** `ActorCombat` (`#[repr(C)]`, 208 bytes, zero implicit padding bytes).

---

## 1. Compile vs Precompiled `.cwasm` Load & `wasmparser` Validation

All guests are real Rust crates compiled to `.wasm` (no inline WAT), with `cranelift_nan_canonicalization(true)` and `consume_fuel(true)` enabled:

| Artifact | Guest Binary | `.cwasm` Size | Cranelift Compile | `.cwasm` Deserialize | Speedup |
| --- | ---: | ---: | ---: | ---: | ---: |
| Batched Core (`kjk-combat-core`, `wasm32-unknown-unknown`) | 58,540 B | 117,728 B | 10.445 ms | **0.036 ms** | **287.1×** |
| WIT Component (`kjk-combat-wit`, `wit-component`) | 28,734 B | 150,504 B | 20.174 ms | **0.066 ms** | **304.1×** |

### Load-Time `wasmparser` Validation for Complete In-Place Reset
- **Wasmtime 29 finding:** `wasmtime::Instance::exports()` only exposes **exported** `Global` and `Table` handles; non-exported internal mutable globals or tables cannot be read or reset on a reused `Instance`.
- By default, `rustc` for `wasm32-unknown-unknown` emits `global 0` (`__stack_pointer`, `mut i32`, mutated via `global.set {0}`) and `__indirect_function_table` (`table 0`, `funcref`) as **unexported** items (`strict_ok = false`, while `rust_g0_ok = true` when checking `table.set`/`table.grow` is empty).
- Adding `-C link-arg=--export=__stack_pointer -C link-arg=--export-table` in `guests/.cargo/config.toml` exports both cleanly (`strict_ok = true` on `kjk_combat_core`, `mod_force_crush`, and `mod_sith_bleed`), allowing the host to snapshot and restore **every** mutable global and indirect table slot alongside linear memory after calling `init_post_load()`, and reject any module with unexported mutable globals or tables at load time.

---

## 2. Ported Subsystem Throughput, WIT Marshaling, and Mechanical Reset Strategies

All variants execute 250 ticks at 125 Hz (7 timed reps after warmup; 50-tick rollback includes snapshot clone + 50 ticks) with bounded 64 KiB guest stack (`-C link-arg=-zstack-size=65536`, `131,072 B` linear memory). Every variant calls `init_post_load()` once before freezing its post-init reset baseline (`POST_INIT_MAGIC = 0x4B4A_4B38` verified alive across every reset) and produces **100% bit-exact BLAKE3 parity** with Native Rust.

### 2.1 40 Actors (Local `macos/aarch64`, Reference BLAKE3: `15c5c9a74ef12c0a`, Real `SimWorld::step` median: `48.51 µs/tick`, 50-tick RB: `2.102 ms`)

| Variant | Median (µs/tick) | p95 (µs/tick) | vs Native | % `SimWorld::step` | 50-tick RB (ms) | RB p95 (ms) | Parity |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Native Rust baseline | 1.05 | 1.10 | 1.00× | 2.17% | 0.056 | 0.058 | BIT-EXACT |
| Batched WASM (`fuel=OFF, nan=OFF`) | 1.99 | 2.16 | 1.90× | 4.11% | 0.122 | 0.130 | BIT-EXACT |
| Batched WASM (`fuel=ON, nan=OFF`) | 2.17 | 2.50 | 2.07× | 4.48% | 0.136 | 0.142 | BIT-EXACT |
| Batched WASM (`fuel=ON, nan=ON`, no reset) | 2.86 | 3.00 | 2.72× | 5.89% | 0.165 | 0.170 | BIT-EXACT |
| Batched WASM (`post-init memcpy reset only`) | 4.67 | 4.71 | 4.45× | 9.63% | 0.265 | 0.269 | BIT-EXACT |
| **Batched WASM (`post-init mem+global+table`)** | **4.70** | **4.77** | **4.48×** | **9.70%** | **0.265** | **0.275** | **BIT-EXACT** |
| Batched WASM (`fresh InstancePre, default`) | 26.01 | 27.38 | 24.75× | 53.61% | 1.276 | 1.497 | BIT-EXACT |
| Batched WASM (`fresh InstancePre, pooling`) | 26.28 | 27.93 | 25.02× | 54.18% | 1.223 | 1.582 | BIT-EXACT |
| WIT Component (`list<T>`, `fuel=ON, nan=ON`) | 37.34 | 38.28 | 35.54× | 76.97% | 1.892 | 1.907 | BIT-EXACT |
| Batched WASM (`MemoryCreator recycled vec`, no guard pages) | 40.71 | 43.17 | 38.75× | 83.92% | 2.089 | 2.146 | BIT-EXACT |

### 2.2 160 Actors (Local `macos/aarch64`, Reference BLAKE3: `43fd44c38a023eb6`, Real `SimWorld::step` median: `64.34 µs/tick`, 50-tick RB: `3.125 ms`)

| Variant | Median (µs/tick) | p95 (µs/tick) | vs Native | % `SimWorld::step` | 50-tick RB (ms) | RB p95 (ms) | Parity |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Native Rust baseline | 7.76 | 7.97 | 1.00× | 12.06% | 0.401 | 0.468 | BIT-EXACT |
| Batched WASM (`fuel=OFF, nan=OFF`) | 11.86 | 12.24 | 1.53× | 18.43% | 0.645 | 0.805 | BIT-EXACT |
| Batched WASM (`fuel=ON, nan=OFF`) | 14.23 | 15.59 | 1.83× | 22.12% | 0.824 | 0.875 | BIT-EXACT |
| Batched WASM (`fuel=ON, nan=ON`, no reset) | 20.04 | 20.38 | 2.58× | 31.14% | 1.065 | 1.148 | BIT-EXACT |
| Batched WASM (`post-init memcpy reset only`) | 22.21 | 23.41 | 2.86× | 34.52% | 1.212 | 1.296 | BIT-EXACT |
| **Batched WASM (`post-init mem+global+table`)** | **22.39** | **23.41** | **2.88×** | **34.80%** | **1.171** | **1.304** | **BIT-EXACT** |
| Batched WASM (`fresh InstancePre, pooling`) | 44.34 | 48.71 | 5.71× | 68.91% | 2.148 | 2.467 | BIT-EXACT |
| Batched WASM (`fresh InstancePre, default`) | 51.95 | 118.79 | 6.69× | 80.74% | 2.331 | 2.586 | BIT-EXACT |
| WIT Component (`list<T>`, `fuel=ON, nan=ON`) | 153.90 | 154.46 | 19.83× | 239.21% | 7.785 | 7.857 | BIT-EXACT |
| Batched WASM (`MemoryCreator recycled vec`, no guard pages) | 225.17 | 229.69 | 29.01× | 349.98% | 11.204 | 11.484 | BIT-EXACT |

### 2.3 Key Engineering Observations

1. **Global + Table Reset Overhead:** Restoring exported mutable `Global`s and `Table` slots (`Global::set` + `Table::set`) on top of post-init linear-memory `memcpy` adds only **+0.03 µs/tick** at 40 actors (`4.70` vs `4.67 µs`) and **+0.18 µs/tick** at 160 actors (`22.39` vs `22.21 µs`), eliminating global/table leak vectors for virtually zero runtime cost.
2. **WIT `list<T>` Marshaling Overhead:** Passing `list<actor-combat>` across the WIT Component boundary adds **+34.48 µs/tick** at 40 actors (`37.34 µs` vs `2.86 µs`) and **+133.86 µs/tick** at 160 actors (`153.90 µs` vs `20.04 µs`, ~`0.84 µs/actor` for lift/lower + guest `Vec` marshaling), exceeding total `SimWorld::step` time at 160 actors (`239.21%`).
3. **Guest Stack Sizing Dominates Mechanical Reset Cost:** With Rust's default `wasm32-unknown-unknown` 1 MiB stack (`1,114,112 B` linear memory), initial-image `memcpy` reset cost ~`14 µs/tick` per guest (`16.93 µs` at 40 actors, `35.71 µs` at 160 actors). Bounding the guest stack to 64 KiB (`-C link-arg=-zstack-size=65536`, shrinking linear memory 8.5× to `131,072 B`) drops reset overhead to **+1.81–2.17 µs/tick**.
4. **Linux `memory_init_cow(false)` Discovery (`34463093f`):** On Linux, Wasmtime 29 defaults `memory_init_cow` to `true`, which assumes mmap-backed linear memory and fails instantiation when paired with a non-mmap custom `MemoryCreator` (`Vec<u8>`). Setting `cfg.memory_init_cow(false)` alongside `memory_reservation(0)` and `memory_guard_size(0)` resolves this cleanly across Linux, Windows, and macOS (with the expected tradeoff of explicit bounds checks vs guard-page elision on `arm64`, while `x86_64` showed smaller bounds-check overhead in CI: `11.67 µs` Linux / `9.02 µs` Windows at 40 actors).

---

## 3. Negative Statelessness Proofs

### 3.1 Linear-Memory Hidden Static (`static mut` + `AtomicU32`)
`kjk-combat-core` increments `HIDDEN_LEAK_ACCUM` and `HIDDEN_LEAK_ATOMIC` on every tick when `leak_mode = 1` and mixes them into actor HP. Running ticks `0..25`, snapshotting at tick `20`, advancing to `25`, restoring tick `20`, and replaying `20..70`:

| Run | Tick 70 BLAKE3 | Leak Counter | Outcome |
| --- | --- | ---: | --- |
| Native Reference | `bc8f68274586b42c` | — | Reference |
| WASM With Per-Tick Reset (clean 0..70) | `bc8f68274586b42c` | 0 | Matches Native |
| WASM With Per-Tick Reset (rollback 20..70) | **`bc8f68274586b42c`** | **0** | **100% BIT-EXACT CONVERGENCE** |
| WASM Without Reset (clean 0..70) | `8b7406e82daeaa3a` | 25 (at tick 25) | Diverged from Native |
| WASM Without Reset (rollback 20..70) | `827b44fd7a412af3` | — | **DIVERGED** (`!= 8b7406e82daeaa3a`) |

### 3.2 Adversarial Mutable Global + Indirect `funcref` Table Leak Proof
An adversarial WASM module built via `wasm-encoder` runs `init_post_load()` once (`mem[0] = 0x4B4A_0001`, `g_leak = 10`, `tbl[0] = fn_add1`, `tbl[1] = fn_mul3`), then on each tick mutates linear memory (`mem[4] += 1`), mutable global (`g_leak += 1`), and at `tick == 5` swaps `tbl[0] = tbl[1]` via `table.set`. Rolling back from tick `25` to `20` and replaying `20..70`:

| Check / Run | BLAKE3 / Result | Outcome |
| --- | --- | --- |
| `wasmparser` strict rejection of unexported `g_leak` / `tbl` | `rejected=true` | Blocked at load time |
| Complete Post-Init Reset (`mem + global + table`, clean 1..70) | `fc0978be7ee50c35` | Reference |
| **Complete Post-Init Reset (`mem + global + table`, rollback 20..70)** | **`fc0978be7ee50c35`** | **100% BIT-EXACT CONVERGENCE** |
| Memory-Only Reset (`g_leak` + `tbl[0]` leaked, clean 1..70) | `9a4e91b075f15129` | Leaked across ticks |
| Memory-Only Reset (`g_leak` + `tbl[0]` leaked, rollback 20..70) | `0132ac7192f9f510` | **DIVERGED** (`!= 9a4e91b075f15129`) |
| No Reset (rollback 20..70) | `5c7ec17ffbb14302` | **DIVERGED** |

---

## 4. Composable Additive Mods & Per-Mod Desync Attribution

Two separate Rust WASM mods run simultaneously alongside `kjk-combat-core` (all 3 reset per tick for memory + exported globals + exported tables, `fuel=ON`, `nan=ON`):

- **Mod A (`mod-force-crush`):** Registers `Force Crush` (`power_id = 0x4B4A_0001`) via `PowerEffectRegistry` + host-owned `CrushedStatus` sparse component section (`CrushedEntry` sorted by `actor_id`), emitting armor-piercing physical Force damage events.
- **Mod B (`mod-sith-bleed`):** Registers `OnBeforeDamage` (priority 10) & `OnAfterDamage` (priority 20) via `DamageHookChain` + host-owned `BleedStatus` sparse component section (`BleedEntry` sorted by `actor_id`), amplifying Force/melee damage (`+15% + 5% * stacks`) and stacking bleeding DoT.

| Metric | 40 Actors (125 ticks) | 160 Actors (125 ticks) |
| --- | ---: | ---: |
| Composed tick (Core + Mod A + Mod B, all reset) | **15.07 µs** (p95 `15.94 µs`) | **48.34 µs** (p95 `51.11 µs`) |
| 50-tick rollback (all 3 WASM modules) | **0.756 ms** (p95 `0.792 ms`) | **2.451 ms** (p95 `2.618 ms`) |
| HP lost: Mod A only vs Mod A + Mod B | `79,371` → **`86,055` centi-HP** | `323,618` → **`348,679` centi-HP** |
| Sparse section peak counts (`crush` / `bleed`) | `10` / `25` | `40` / `98` |
| Order-deterministic (`[A, B] == [B, A]`) world BLAKE3 | `cf3a548b78ac1443` | `310ea6b77c7a85f9` |

**Desync Attribution Proof:** Injecting a perturbation into `mod-sith-bleed` at tick `37` immediately triggers world digest divergence at `tick = 37`, with per-section digests proving:
- `("mod-force-crush", "CrushedStatus")` at tick 37: `f047339c6e8f7312 == f047339c6e8f7312` (**unchanged**)
- `("mod-sith-bleed", "BleedStatus")` at tick 37: `f640899f49a0460c -> a74ee9d6a8d4aa51` (**diverged → pinpoints `mod-sith-bleed` / `BleedStatus` @ tick 37**)

---

## 5. Verified 3-OS CI Results (PR #964, Run `46839223619` @ `34463093f`) & Caveats

[`.github/workflows/wasm-determinism-spike.yml`](../.github/workflows/wasm-determinism-spike.yml) (`workflow_dispatch` + path-scoped `pull_request`) passed 100% across all 3 OSes in run `46839223619` (`34463093f`), with `cross-os-compare` confirming **zero diff across all 9 `CROSS_OS_DIGEST` hashes**:

| Variant / Metric (Median µs/tick) | `linux/x86_64` (40 / 160) | `windows/x86_64` (40 / 160) | `macos/aarch64` CI (40 / 160) | Cross-OS BLAKE3 |
| --- | ---: | ---: | ---: | --- |
| Real `SimWorld::step` (`Level::arena`) | 75.21 / 99.52 | 58.24 / 89.74 | 71.44 / 187.50 | — |
| Native Rust baseline | 2.29 / 13.33 | 1.59 / 8.79 | 1.96 / 25.77 | BIT-EXACT |
| Batched WASM (`initial-image memcpy reset`) | **7.33 / 33.57** | **4.49 / 25.86** | **13.31 / 52.59** | **BIT-EXACT** |
| Batched WASM (`MemoryCreator recycled vec`) | 11.67 / 40.48 | 9.02 / 31.60 | 58.66 / 222.05 | BIT-EXACT |
| Batched WASM (`fresh InstancePre, pooling`) | 44.31 / 82.85 | 54.71 / 74.00 | 41.89 / 119.38 | BIT-EXACT |
| Batched WASM (`fresh InstancePre, default`) | 66.56 / 109.74 | 60.54 / 84.77 | 117.45 / 133.80 | BIT-EXACT |
| WIT Component (`list<T>`, `fuel=ON, nan=ON`) | 37.15 / 158.33 | 28.23 / 122.29 | 61.50 / 264.40 | BIT-EXACT |
| Composed Mods (`Core + Mod A + Mod B`) | **19.51 / 53.22** | **12.30 / 37.58** | **30.80 / 99.32** | **BIT-EXACT** |

- **Verified Cross-OS Digests (`ubuntu-latest == windows-latest == macos-latest`):**
  - `core_40_actors`: `15c5c9a74ef12c0a577f95626712f575896667fa0d679cf9a8d67ad87511fcf9`
  - `core_160_actors`: `43fd44c38a023eb635ba6aac5d8ebe39d563d6c37daca80158fe1dc34a510b03`
  - `stateless_reset_rollback`: `bc8f68274586b42caf86ebb343bce234fde59253f36490246596721df182602b`
  - `global_table_complete_reset_rollback`: `fc0978be7ee50c3579a11c50b52cb7cb382ec8c05bb427bbf4e5b37bbe372298` *(local run; pending CI re-run after push)*
  - `composed_40_world`: `cf3a548b78ac1443ff0eb9d7613b25f9a6de6228c456810db051289e25d9a5d6`
  - `composed_160_world`: `310ea6b77c7a85f9c330c53ec408cac6aeb73f5e096d6a4708ffbad0021b246d`

- **Candid Caveats:**
  1. `SimWorld::step` in `Level::arena()` primarily steps wandering/collision/mind ticks for wanderers, whereas Spike #8's ported subsystem steps all 40 or 160 actors in active Force-buffed combat; `% SimWorld::step` percentages compare against that wandering arena baseline.
  2. In-place post-init reset (`mem + global + table`) requires all mutable globals and tables to be exported (enforced by the `wasmparser` validator at load time via `-C link-arg=--export=__stack_pointer --export-table`); any guest with unexported mutable globals/tables is rejected (or must run via `PoolingAllocationConfig` fresh instances).
  3. `kjk-combat-wit` compiles with `wasm32-unknown-unknown` + `wit-component` (`ComponentEncoder`) rather than `wasm32-wasip2` directly because `wasm32-wasip2` `std` pulls WASI preview2 OS imports (`wasi:cli/*`, `wasi:clocks/monotonic-clock`, `wasi:io/*`) unsuitable for deterministic sandboxed sim guests.
