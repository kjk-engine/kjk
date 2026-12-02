# Spike #8 Findings: Real KJK WASM Subsystem, Mechanical Dirty-Page Reset, Composable Mods, and 3-OS CI

- **Branch:** `spike/wasm-dogfood-ci` (off `origin/main` `b1e9bd1c3`)
- **Host / Toolchain:** `macos/aarch64`, Rust `1.98.1` (`--release`), `wasmtime = 29.0.1` (`cranelift`, `component-model`, `pooling-allocator`), `wit-bindgen = 0.57.1`, `wit-component = 0.247.0`, `blake3 = 1.8.9`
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

## 1. Compile vs Precompiled `.cwasm` Load

Both guests are real Rust crates compiled to `.wasm` (no inline WAT), with `cranelift_nan_canonicalization(true)` and `consume_fuel(true)` enabled:

| Artifact | Guest Binary | `.cwasm` Size | Cranelift Compile | `.cwasm` Deserialize | Speedup |
| --- | ---: | ---: | ---: | ---: | ---: |
| Batched Core (`kjk-combat-core`, `wasm32-unknown-unknown`) | 58,356 B | 117,336 B | 6.486 ms | **0.034 ms** | **191.0×** |
| WIT Component (`kjk-combat-wit`, `wit-component`) | 28,687 B | 150,464 B | 17.431 ms | **0.046 ms** | **376.9×** |

---

## 2. Ported Subsystem Throughput, WIT Marshaling, and Mechanical Reset Strategies

All variants execute 250 ticks at 125 Hz (7 timed reps after warmup; 50-tick rollback includes snapshot clone + 50 ticks) with bounded 64 KiB guest stack (`-C link-arg=-zstack-size=65536`, `131,072 B` linear memory). Every variant produced **100% bit-exact BLAKE3 parity** with Native Rust.

### 2.1 40 Actors (Reference BLAKE3: `15c5c9a74ef12c0a`, Real `SimWorld::step` median: `46.31 µs/tick`, 50-tick RB: `2.178 ms`)

| Variant | Median (µs/tick) | p95 (µs/tick) | vs Native | % `SimWorld::step` | 50-tick RB (ms) | RB p95 (ms) | Parity |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Native Rust baseline | 1.08 | 1.35 | 1.00× | 2.33% | 0.056 | 0.071 | BIT-EXACT |
| Batched WASM (`fuel=OFF, nan=OFF`) | 1.96 | 2.18 | 1.82× | 4.24% | 0.118 | 0.129 | BIT-EXACT |
| Batched WASM (`fuel=ON, nan=OFF`) | 2.39 | 3.96 | 2.22× | 5.17% | 0.144 | 0.244 | BIT-EXACT |
| Batched WASM (`fuel=ON, nan=ON`, no reset) | 2.65 | 2.72 | 2.46× | 5.72% | 0.171 | 0.199 | BIT-EXACT |
| **Batched WASM (`fuel=ON, nan=ON`, initial-image memcpy reset)** | **4.84** | **5.06** | **4.50×** | **10.46%** | **0.254** | **0.273** | **BIT-EXACT** |
| Batched WASM (`fresh InstancePre, pooling`) | 17.90 | 18.75 | 16.62× | 38.64% | 0.914 | 1.083 | BIT-EXACT |
| Batched WASM (`fresh InstancePre, default`) | 24.50 | 26.16 | 22.75× | 52.90% | 1.097 | 1.232 | BIT-EXACT |
| WIT Component (`list<T>`, `fuel=ON, nan=ON`) | 35.91 | 36.51 | 33.34× | 77.54% | 1.833 | 1.994 | BIT-EXACT |
| Batched WASM (`MemoryCreator recycled vec`, no guard pages) | 41.31 | 43.67 | 38.36× | 89.20% | 1.925 | 2.151 | BIT-EXACT |

### 2.2 160 Actors (Reference BLAKE3: `43fd44c38a023eb6`, Real `SimWorld::step` median: `66.33 µs/tick`, 50-tick RB: `3.166 ms`)

| Variant | Median (µs/tick) | p95 (µs/tick) | vs Native | % `SimWorld::step` | 50-tick RB (ms) | RB p95 (ms) | Parity |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| Native Rust baseline | 7.54 | 7.95 | 1.00× | 11.37% | 0.428 | 0.457 | BIT-EXACT |
| Batched WASM (`fuel=OFF, nan=OFF`) | 12.13 | 12.71 | 1.61× | 18.28% | 0.651 | 0.705 | BIT-EXACT |
| Batched WASM (`fuel=ON, nan=OFF`) | 15.70 | 16.43 | 2.08× | 23.67% | 0.847 | 0.906 | BIT-EXACT |
| Batched WASM (`fuel=ON, nan=ON`, no reset) | 19.39 | 20.14 | 2.57× | 29.24% | 1.053 | 1.165 | BIT-EXACT |
| **Batched WASM (`fuel=ON, nan=ON`, initial-image memcpy reset)** | **22.16** | **22.77** | **2.94×** | **33.41%** | **1.199** | **1.620** | **BIT-EXACT** |
| Batched WASM (`fresh InstancePre, pooling`) | 36.77 | 39.35 | 4.88× | 55.44% | 1.926 | 2.146 | BIT-EXACT |
| Batched WASM (`fresh InstancePre, default`) | 41.96 | 44.55 | 5.56× | 63.26% | 2.107 | 2.210 | BIT-EXACT |
| WIT Component (`list<T>`, `fuel=ON, nan=ON`) | 159.34 | 164.17 | 21.13× | 240.22% | 7.835 | 8.321 | BIT-EXACT |
| Batched WASM (`MemoryCreator recycled vec`, no guard pages) | 218.70 | 229.13 | 29.00× | 329.71% | 10.772 | 11.555 | BIT-EXACT |

### 2.3 Key Engineering Observations

1. **WIT `list<T>` Marshaling Overhead:** Passing `list<actor-combat>` across the WIT Component boundary adds **+33.26 µs/tick** at 40 actors (`35.91 µs` vs `2.65 µs`) and **+139.95 µs/tick** at 160 actors (`159.34 µs` vs `19.39 µs`, ~`0.87 µs/actor` for lift/lower + guest `Vec` marshaling), exceeding total `SimWorld::step` time at 160 actors (`240.22%`). Batched linear-memory ABI stays under a third of `SimWorld::step` even with full NaN canonicalization, fuel metering, and per-tick memory reset (`22.16 µs`, `33.41%`).
2. **Guest Stack Sizing Dominates Mechanical Reset Cost:** With Rust's default `wasm32-unknown-unknown` 1 MiB stack (`1,114,112 B` linear memory), initial-image `memcpy` reset cost ~`14 µs/tick` per guest (`16.93 µs` at 40 actors, `35.71 µs` at 160 actors; `PoolingAllocationConfig` `82.17 µs` / `101.07 µs`). Bounding the guest stack to 64 KiB (`-C link-arg=-zstack-size=65536`, shrinking linear memory 8.5× to `131,072 B`) drops initial-image `memcpy` reset overhead to **+2.19 µs/tick** (40 actors) and **+2.77 µs/tick** (160 actors).
3. **`MemoryCreator` Tradeoff:** Portable `MemoryCreator` without OS `mmap`/`VirtualAlloc` guard pages (`memory_reservation(0)`, `memory_guard_size(0)`) forces explicit Cranelift bounds checks on every load/store, costing `218.70 µs/tick` at 160 actors (~10× slower than `initial-image memcpy` with Wasmtime's default virtual-memory guard pages).

---

## 3. Negative Statelessness Proof

`kjk-combat-core` contains deliberate hidden mutable globals (`static mut HIDDEN_LEAK_ACCUM` + `static HIDDEN_LEAK_ATOMIC: AtomicU32`) incremented on every tick when `leak_mode = 1` and mixed into actor HP:

- Run ticks `0..25`, capture host actor snapshot at tick `20`, advance to tick `25`, restore tick `20` host snapshot, and replay ticks `20..70`:

| Run | Tick 70 BLAKE3 | Leak Counter | Outcome |
| --- | --- | ---: | --- |
| Native Reference | `bc8f68274586b42c` | — | Reference |
| WASM With Per-Tick Memory Reset (clean 0..70) | `bc8f68274586b42c` | 0 | Matches Native |
| WASM With Per-Tick Memory Reset (rollback 20..70) | **`bc8f68274586b42c`** | **0** | **100% BIT-EXACT CONVERGENCE** |
| WASM Without Reset (clean 0..70) | `8b7406e82daeaa3a` | 25 (at tick 25) | Diverged from Native |
| WASM Without Reset (rollback 20..70) | `827b44fd7a412af3` | — | **DIVERGED** (`!= 8b7406e82daeaa3a`) |

---

## 4. Composable Additive Mods & Per-Mod Desync Attribution

Two separate Rust WASM mods run simultaneously alongside `kjk-combat-core` (all 3 reset per tick via initial-image `memcpy`, `fuel=ON`, `nan=ON`):

- **Mod A (`mod-force-crush`):** Registers `Force Crush` (`power_id = 0x4B4A_0001`) via `PowerEffectRegistry` + host-owned `CrushedStatus` sparse component section (`CrushedEntry` sorted by `actor_id`), emitting armor-piercing physical Force damage events.
- **Mod B (`mod-sith-bleed`):** Registers `OnBeforeDamage` (priority 10) & `OnAfterDamage` (priority 20) via `DamageHookChain` + host-owned `BleedStatus` sparse component section (`BleedEntry` sorted by `actor_id`), amplifying Force/melee damage (`+15% + 5% * stacks`) and stacking bleeding DoT.

| Metric | 40 Actors (125 ticks) | 160 Actors (125 ticks) |
| --- | ---: | ---: |
| Composed tick (Core + Mod A + Mod B, all reset) | **15.60 µs** (p95 `20.45 µs`) | **49.20 µs** (p95 `49.94 µs`) |
| 50-tick rollback (all 3 WASM modules) | **0.759 ms** (p95 `0.852 ms`) | **2.367 ms** (p95 `2.473 ms`) |
| HP lost: Mod A only vs Mod A + Mod B | `79,371` → **`86,055` centi-HP** | `323,618` → **`348,679` centi-HP** |
| Sparse section peak counts (`crush` / `bleed`) | `10` / `25` | `40` / `98` |
| Order-deterministic (`[A, B] == [B, A]`) world BLAKE3 | `cf3a548b78ac1443` | `310ea6b77c7a85f9` |

**Desync Attribution Proof:** Injecting a perturbation into `mod-sith-bleed` at tick `37` immediately triggers world digest divergence at `tick = 37`, with per-section digests proving:
- `("mod-force-crush", "CrushedStatus")` at tick 37: `f047339c6e8f7312 == f047339c6e8f7312` (**unchanged**)
- `("mod-sith-bleed", "BleedStatus")` at tick 37: `f640899f49a0460c -> a74ee9d6a8d4aa51` (**diverged → pinpoints `mod-sith-bleed` / `BleedStatus` @ tick 37**)

---

## 5. 3-OS Determinism CI Workflow & Candid Caveats

- Added [`.github/workflows/wasm-determinism-spike.yml`](../.github/workflows/wasm-determinism-spike.yml) triggered by `workflow_dispatch` and `pull_request` scoped strictly to `spikes/wasm-dogfood/**` and `.github/workflows/wasm-determinism-spike.yml`, building all 4 Rust WASM guests and verifying bit-identical BLAKE3 digests across `ubuntu-latest`, `windows-latest`, and `macos-latest`.
- **Caveats & Honest Limitations:**
  1. `SimWorld::step` in `Level::arena()` primarily steps wandering/collision/mind ticks for wanderers, whereas Spike #8's ported subsystem steps all 40 or 160 actors in active Force-buffed combat; `% SimWorld::step` percentages compare against that wandering arena baseline.
  2. Initial-image `memcpy` reset restores linear memory (`0..len`) and relies on Rust C-ABI exports returning `__stack_pointer` cleanly; if untrusted mods could declare custom mutable WASM `global`s outside linear memory, hosts should either reset exported/mutable WASM globals explicitly or use `PoolingAllocationConfig` fresh-instance reset (`17.90 µs` / `36.77 µs`).
  3. `kjk-combat-wit` compiles with `wasm32-unknown-unknown` + `wit-component` (`ComponentEncoder`) rather than `wasm32-wasip2` directly because `wasm32-wasip2` `std` pulls WASI preview2 OS imports (`wasi:cli/*`, `wasi:clocks/monotonic-clock`, `wasi:io/*`) unsuitable for deterministic sandboxed sim guests.
  4. The 3-OS CI workflow is ready on branch `spike/wasm-dogfood-ci` and has not yet been executed on GitHub Actions remote Linux/Windows runners (local verification executed on `macos/aarch64`).
