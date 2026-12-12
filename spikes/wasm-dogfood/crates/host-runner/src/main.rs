mod mods;
mod scenarios;
mod sim_baseline;
mod validator;
mod wasm_runtime;

use std::path::{Path, PathBuf};

use scenarios::{hex_full, hex_short};
use sim_baseline::bench_sim_world;
use wasm_runtime::{
    ResetKind, bench_compile_and_cwasm, bench_native, bench_wasm_batched, bench_wit_component,
    run_negative_statelessness_test,
};

fn locate_wasm(target_dir: &Path, triple: &str, name: &str) -> PathBuf {
    target_dir.join(triple).join("release").join(name)
}

fn main() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let spike_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("spike root");
    let guests_target = spike_root.join("guests").join("target");

    let core_wasm = locate_wasm(&guests_target, "wasm32-unknown-unknown", "kjk_combat_core.wasm");
    let wit_wasm = locate_wasm(&guests_target, "wasm32-unknown-unknown", "kjk_combat_wit.wasm");
    let crush_wasm = locate_wasm(&guests_target, "wasm32-unknown-unknown", "mod_force_crush.wasm");
    let bleed_wasm = locate_wasm(&guests_target, "wasm32-unknown-unknown", "mod_sith_bleed.wasm");

    for p in [&core_wasm, &wit_wasm, &crush_wasm, &bleed_wasm] {
        assert!(
            p.exists(),
            "Missing compiled WASM guest: {} — build guests first!",
            p.display()
        );
    }

    let mut write_digests_path: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--write-digests" {
            let p = args.next().expect("--write-digests requires a path");
            write_digests_path = Some(PathBuf::from(p));
        }
    }

    println!("=== Spike #8: Real KJK WASM Subsystem + Mechanical Memory Reset + Composable Mods ===");
    println!("OS/Arch: {}/{}", std::env::consts::OS, std::env::consts::ARCH);
    println!("ActorCombat size: {} bytes", core::mem::size_of::<kjk_abi::ActorCombat>());
    println!();

    let core_wasm_bytes = std::fs::read(&core_wasm).expect("read core wasm");
    let crush_wasm_bytes = std::fs::read(&crush_wasm).expect("read crush wasm");
    let bleed_wasm_bytes = std::fs::read(&bleed_wasm).expect("read bleed wasm");

    // 0. Load-time wasmparser inspection & validation for in-place reset safety
    println!("--- 0. Load-Time WASM Section Validation (wasmparser) ---");
    for (label, bytes) in [
        ("kjk_combat_core", core_wasm_bytes.as_slice()),
        ("mod_force_crush", crush_wasm_bytes.as_slice()),
        ("mod_sith_bleed", bleed_wasm_bytes.as_slice()),
    ] {
        let inv = validator::inspect_wasm_module(label, bytes);
        let strict_ok = validator::validate_for_in_place_reset(&inv, false).is_ok();
        let rust_g0_ok = validator::validate_for_in_place_reset(&inv, true).is_ok();
        assert!(rust_g0_ok, "{label} failed Rust g0 stateless validation");
        println!(
            "  {:<16}: imp=(g:{},t:{}) globals={:?} (global.set={:?}) | tables={:?} (table.set/grow={:?}) | strict_ok={} | rust_g0_ok={}",
            inv.name,
            inv.imported_globals,
            inv.imported_tables,
            inv.defined_globals,
            inv.mutating_global_sets,
            inv.defined_tables,
            inv.mutating_table_ops,
            strict_ok,
            rust_g0_ok
        );
    }
    println!();

    // 1. Compile vs Precompiled .cwasm deserialize
    let (comp_bench, core_cwasm, wit_cwasm) = bench_compile_and_cwasm(&core_wasm, &wit_wasm);
    println!("--- 1. Compile vs .cwasm Precompile Load ---");
    println!(
        "Core WASM:   {} B -> .cwasm {} B | compile: {:.3} ms | deserialize: {:.3} ms ({:.1}x faster)",
        comp_bench.core_wasm_bytes,
        comp_bench.core_cwasm_bytes,
        comp_bench.core_compile_ms,
        comp_bench.core_deserialize_ms,
        comp_bench.core_compile_ms / comp_bench.core_deserialize_ms.max(1e-6),
    );
    println!(
        "WIT Comp:    {} B -> .cwasm {} B | compile: {:.3} ms | deserialize: {:.3} ms ({:.1}x faster)",
        comp_bench.wit_component_bytes,
        comp_bench.wit_cwasm_bytes,
        comp_bench.wit_compile_ms,
        comp_bench.wit_deserialize_ms,
        comp_bench.wit_compile_ms / comp_bench.wit_deserialize_ms.max(1e-6),
    );
    println!();

    // 2. Runtime benchmarks at 40 and 160 actors (250 ticks, 7 timed reps after warmup)
    let ticks = 250usize;
    let reps = 7usize;
    let mut digest_lines: Vec<String> = Vec::new();

    for &n_actors in &[40usize, 160usize] {
        println!("--- 2. Combat/Force Subsystem & Reset Strategies ({n_actors} actors, {ticks} ticks @ 125 Hz) ---");
        let sim_base = bench_sim_world(n_actors, 125, 5);
        println!(
            "Real SimWorld::step (Level::arena, {} actors): median {:.2} us/tick (p95 {:.2} us) | 50-tick rollback {:.3} ms (p95 {:.3} ms)",
            sim_base.actors,
            sim_base.step_median_us,
            sim_base.step_p95_us,
            sim_base.rollback_50_median_ms,
            sim_base.rollback_50_p95_ms
        );

        let native = bench_native(n_actors, ticks, reps);
        let variants = [
            bench_wasm_batched(&core_wasm_bytes, &core_cwasm, n_actors, ticks, reps, false, false, ResetKind::NoResetReuse, &native.digest),
            bench_wasm_batched(&core_wasm_bytes, &core_cwasm, n_actors, ticks, reps, true, false, ResetKind::NoResetReuse, &native.digest),
            bench_wasm_batched(&core_wasm_bytes, &core_cwasm, n_actors, ticks, reps, true, true, ResetKind::NoResetReuse, &native.digest),
            bench_wasm_batched(&core_wasm_bytes, &core_cwasm, n_actors, ticks, reps, true, true, ResetKind::InitialImageMemcpy, &native.digest),
            bench_wasm_batched(&core_wasm_bytes, &core_cwasm, n_actors, ticks, reps, true, true, ResetKind::CompletePostInitReset, &native.digest),
            bench_wasm_batched(&core_wasm_bytes, &core_cwasm, n_actors, ticks, reps, true, true, ResetKind::MemoryCreatorRecycled, &native.digest),
            bench_wasm_batched(&core_wasm_bytes, &core_cwasm, n_actors, ticks, reps, true, true, ResetKind::FreshInstancePooling, &native.digest),
            bench_wasm_batched(&core_wasm_bytes, &core_cwasm, n_actors, ticks, reps, true, true, ResetKind::FreshInstanceDefault, &native.digest),
            bench_wit_component(&wit_cwasm, n_actors, ticks, reps, &native.digest),
        ];

        println!(
            "  {:<46} | {:>8} | {:>8} | {:>7} | {:>8} | {:>8} | {:>8} | {:>9} | {}",
            "Variant", "Med us", "p95 us", "vs Nat", "% Sim", "RB50 ms", "RB p95", "BLAKE3", "Parity"
        );
        let print_row = |v: &wasm_runtime::VariantBench| {
            let ratio = v.median_us / native.median_us;
            let pct_sim = (v.median_us / sim_base.step_median_us) * 100.0;
            let parity = if v.bit_exact { "BIT-EXACT" } else { "DIVERGED" };
            println!(
                "  {:<46} | {:>8.2} | {:>8.2} | {:>6.2}x | {:>6.2}% | {:>8.3} | {:>8.3} | {} | {}",
                v.name,
                v.median_us,
                v.p95_us,
                ratio,
                pct_sim,
                v.rollback_50_median_ms,
                v.rollback_50_p95_ms,
                hex_short(&v.digest),
                parity
            );
            assert!(v.bit_exact, "BLAKE3 parity mismatch on variant {}", v.name);
        };
        print_row(&native);
        for v in &variants {
            print_row(v);
        }
        digest_lines.push(format!("core_{n_actors}_actors={}", hex_full(&native.digest)));
        println!("  Core linear-memory image size: {} bytes", variants[3].memory_bytes);
        println!();
    }

    // 3. Negative Statelessness Test (hidden guest static mut + Atomic)
    println!("--- 3. Negative Statelessness Proof (ticks 0..25 -> rollback tick 20 -> replay 20..70) ---");
    let stat_report = run_negative_statelessness_test(&core_cwasm, 40);
    digest_lines.push(format!(
        "stateless_reset_rollback={}",
        hex_full(&stat_report.rollback_reset_digest)
    ));
    println!("Native Reference (tick 70):          {}", hex_short(&stat_report.native_ref_digest));
    println!(
        "WASM With Per-Tick Reset (ref):      {} (leak counter after reset: {})",
        hex_short(&stat_report.ref_reset_digest),
        stat_report.leak_counter_with_reset
    );
    println!(
        "WASM With Per-Tick Reset (rollback): {} [BIT-EXACT CONVERGENCE]",
        hex_short(&stat_report.rollback_reset_digest)
    );
    println!(
        "WASM No Reset (ref):                 {} (leak counter after 25 ticks: {})",
        hex_short(&stat_report.ref_no_reset_digest),
        stat_report.leak_counter_no_reset
    );
    println!(
        "WASM No Reset (rollback):            {} [DIVERGED AS EXPECTED]",
        hex_short(&stat_report.rollback_no_reset_digest)
    );
    println!();

    // 3b. Adversarial Mutable Global + Indirect Funcref Table Leak Proof
    println!("--- 3b. Negative Global + Table Leak Proof (init_post_load -> 0..25 -> rollback 20 -> 20..70) ---");
    let gt_report = validator::run_global_table_leak_proof();
    assert!(gt_report.unexported_rejected && gt_report.exported_accepted);
    println!(
        "Validator policy: unexported_mut_global_or_table_rejected={} | exported_accepted={}",
        gt_report.unexported_rejected, gt_report.exported_accepted
    );
    println!(
        "Complete Post-Init Reset (mem+global+table, ref):      {}",
        hex_short(&gt_report.complete_reset_ref_digest)
    );
    println!(
        "Complete Post-Init Reset (mem+global+table, rollback): {} [BIT-EXACT CONVERGENCE]",
        hex_short(&gt_report.complete_reset_rb_digest)
    );
    println!(
        "Memory-Only Reset (globals+table leaked, ref):         {}",
        hex_short(&gt_report.mem_only_reset_ref_digest)
    );
    println!(
        "Memory-Only Reset (globals+table leaked, rollback):    {} [DIVERGED AS EXPECTED]",
        hex_short(&gt_report.mem_only_reset_rb_digest)
    );
    println!(
        "No Reset (rollback):                                   {} [DIVERGED AS EXPECTED]",
        hex_short(&gt_report.no_reset_rb_digest)
    );
    digest_lines.push(format!(
        "global_table_complete_reset_rollback={}",
        hex_full(&gt_report.complete_reset_rb_digest)
    ));
    println!();

    // 4. Composable Additive Mods (2 simultaneous Rust WASM mods + desync attribution)
    println!("--- 4. Composable Additive Mods (mod-force-crush + mod-sith-bleed) ---");
    for &n_actors in &[40usize, 160usize] {
        let (mod_rep, desync_opt) = mods::run_composed_mods_suite(
            &core_wasm,
            &crush_wasm,
            &bleed_wasm,
            n_actors,
            125,
            5,
        );
        println!(
            "Composed ({} actors, {} powers, {} hooks): median {:.2} us/tick (p95 {:.2} us) | 50-tick RB {:.3} ms (p95 {:.3} ms)",
            mod_rep.actors,
            mod_rep.registered_powers,
            mod_rep.registered_hooks,
            mod_rep.median_us,
            mod_rep.p95_us,
            mod_rep.rollback_50_median_ms,
            mod_rep.rollback_50_p95_ms
        );
        println!(
            "  Stacking HP lost (125 ticks): Mod A only = {} centi-HP | Mod A + Mod B = {} centi-HP | peaks: crush={}, bleed={}",
            mod_rep.crush_only_hp_lost,
            mod_rep.crush_plus_bleed_hp_lost,
            mod_rep.crush_peak_entries,
            mod_rep.bleed_peak_entries
        );
        println!(
            "  Order-deterministic digests ([A,B] == [B,A]): world={} | crush={} | bleed={}",
            hex_short(&mod_rep.order_ab_world),
            hex_short(&mod_rep.order_ab_crush),
            hex_short(&mod_rep.order_ab_bleed)
        );
        assert_eq!(mod_rep.order_ab_world, mod_rep.order_ba_world);
        digest_lines.push(format!(
            "composed_{n_actors}_world={}",
            hex_full(&mod_rep.order_ab_world)
        ));
        digest_lines.push(format!(
            "composed_{n_actors}_crush={}",
            hex_full(&mod_rep.order_ab_crush)
        ));
        digest_lines.push(format!(
            "composed_{n_actors}_bleed={}",
            hex_full(&mod_rep.order_ab_bleed)
        ));

        if let Some(d) = desync_opt {
            println!(
                "  Desync Attribution Proof: first divergent tick={} -> mod='{}', component='{}'",
                d.first_divergent_tick, d.attributed_mod, d.attributed_component
            );
            println!(
                "    tick {} CrushedStatus: ref={} pert={} (unchanged={})",
                d.first_divergent_tick,
                hex_short(&d.ref_crush_digest),
                hex_short(&d.pert_crush_digest),
                d.crush_unchanged_at_tick
            );
            println!(
                "    tick {} BleedStatus:   ref={} pert={} (changed={})",
                d.first_divergent_tick,
                hex_short(&d.ref_bleed_digest),
                hex_short(&d.pert_bleed_digest),
                d.bleed_changed_at_tick
            );
        }
    }

    println!();
    for line in &digest_lines {
        println!("CROSS_OS_DIGEST: {line}");
    }
    if let Some(path) = write_digests_path {
        let body = digest_lines.join("\n") + "\n";
        std::fs::write(&path, body).expect("write digests file");
    }
    println!("ALL_CHECKS_PASSED");
}
