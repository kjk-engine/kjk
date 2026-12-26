//! Phase 2B.4 bandwidth limits and empirical traffic measurements for synced
//! mod components (`docs/NET.md`, `docs/MODS.md`).

use std::path::PathBuf;
use std::sync::Arc;

use net::session::{probes, sessions};
use sim::hooks::{
    ComponentDescriptor, ComponentRowMut, ComponentSize, ComponentSync, ComponentTick, HookKey,
    Hooks, ModHooks, StatDelta, read_u32_le, write_u32_le,
};

fn solved_with_components(id: &str, toml_components: &str) -> record::SolvedMod {
    let toml = format!(
        "[mod]\n\
         id = \"{id}\"\n\
         name = \"{id}\"\n\
         version = \"0.1.0\"\n\
         game = \"tsl\"\n\
         engine_api = \"0.1\"\n\
         \n\
         [capabilities]\n\
         components = true\n\
         \n\
         {toml_components}"
    );
    let manifest = record::ModManifest::from_toml(&toml).expect("valid component manifest");
    record::SolvedMod {
        manifest,
        root: PathBuf::from(format!("/virtual/{id}")),
        profile_index: None,
    }
}

#[test]
fn component_mount_limits_are_enforced_and_name_mods() {
    approved_tests::init_stage_plugins();
    // 32 B/char single mod all_peers: allowed.
    let ok_32 = solved_with_components(
        "ok-mod",
        "[components.a]\nsize = 32\nsync = \"all_peers\"\n",
    );
    assert!(session::mod_hooks::resolve_components(std::slice::from_ref(&ok_32)).is_ok());

    // 33 B/char single mod all_peers (16 + 17): refused naming mod and 32 limit.
    let over_per_mod = solved_with_components(
        "greedy-mod",
        "[components.a]\nsize = 16\nsync = \"all_peers\"\n\
         [components.b]\nsize = 17\nsync = \"all_peers\"\n",
    );
    let err = session::mod_hooks::resolve_components(&[over_per_mod])
        .expect_err("over 32 B/char per mod must be refused");
    assert!(err.contains("greedy-mod"), "{err}");
    assert!(err.contains("32"), "{err}");

    // 3 mods x 32 B = 96 B/char total all_peers: allowed.
    let m1 = solved_with_components("mod-a", "[components.x]\nsize = 32\nsync = \"all_peers\"\n");
    let m2 = solved_with_components("mod-b", "[components.x]\nsize = 32\nsync = \"all_peers\"\n");
    let m3 = solved_with_components("mod-c", "[components.x]\nsize = 32\nsync = \"all_peers\"\n");
    let m4 = solved_with_components("mod-d", "[components.x]\nsize = 32\nsync = \"all_peers\"\n");
    assert!(session::mod_hooks::resolve_components(&[m1.clone(), m2.clone(), m3.clone()]).is_ok());

    // 4 mods x 32 B = 128 B/char total all_peers: refused naming mods and 96 limit.
    let err = session::mod_hooks::resolve_components(&[m1, m2, m3, m4])
        .expect_err("over 96 B/char total all_peers must be refused");
    assert!(err.contains("mod-a") && err.contains("mod-d"), "{err}");
    assert!(err.contains("96"), "{err}");

    // 512 B/char authority_only: allowed.
    let ok_auth = solved_with_components(
        "auth-ok",
        "[components.notes]\nmax = 512\nsync = \"authority_only\"\n",
    );
    assert!(session::mod_hooks::resolve_components(&[ok_auth]).is_ok());

    // 4 KiB authority_only in one mod: allowed. One byte more: refused naming mod and limit.
    let blocks = |count: usize, last: usize| {
        let block = |nth: usize, max: usize| {
            format!("[components.c{nth}]\nmax = {max}\nsync = \"authority_only\"\n")
        };
        let whole: String = (1..count).map(|nth| block(nth, 512)).collect();
        format!("{whole}{}", block(count, last))
    };
    let full = solved_with_components("auth-heavy", &blocks(8, 512));
    assert!(session::mod_hooks::resolve_components(std::slice::from_ref(&full)).is_ok());
    let over_auth = solved_with_components("auth-heavy", &blocks(9, 1));
    let err = session::mod_hooks::resolve_components(&[over_auth])
        .expect_err("over 4 KiB authority_only must be refused");
    assert!(err.contains("auth-heavy"), "{err}");
    assert!(err.contains("4096"), "{err}");

    // A mod within its own 512 B is not the one to blame when another mod takes too much.
    let small = solved_with_components(
        "auth-small",
        "[components.notes]\nmax = 512\nsync = \"authority_only\"\n",
    );
    let err = session::mod_hooks::resolve_components(&[full, small])
        .expect_err("over 4 KiB authority_only of two mods must be refused");
    assert!(err.contains("auth-heavy"), "{err}");
    assert!(!err.contains("auth-small"), "{err}");
}

#[derive(Clone, Copy)]
enum Mode {
    /// No mod components (baseline for comparing added traffic).
    NoMod,
    /// 8-byte Sith Bleed timestamps `(start_ms, end_ms)` refreshed every 12 s.
    SithBleed,
    /// 32-byte payload mutating every single tick.
    ChurnEveryTick,
    /// 32-byte payload mutating once every 1,000 ms (125 ticks).
    ChurnOncePerSec,
}

struct BenchMods {
    mode: Mode,
    desc: ComponentDescriptor,
}

impl BenchMods {
    fn new(mode: Mode) -> Arc<Self> {
        let (mod_id, component_id, bytes) = match mode {
            Mode::NoMod => ("none", "none", 8),
            Mode::SithBleed => ("sith-bleed", "bleed", 8),
            Mode::ChurnEveryTick => ("churn-tick", "state", 32),
            Mode::ChurnOncePerSec => ("churn-1hz", "state", 32),
        };
        Arc::new(Self {
            mode,
            desc: ComponentDescriptor {
                mod_id: mod_id.into(),
                component_id: component_id.into(),
                size: ComponentSize::Fixed(bytes),
                sync: ComponentSync::AllPeers,
                mod_index: 0,
                local_index: 0,
            },
        })
    }
}

struct BenchTick(Mode);

impl ComponentTick for BenchTick {
    fn tick_component(
        &self,
        now_ms: u64,
        dt_ms: u32,
        comp_index: u16,
        _stride: u16,
        rows: &mut [ComponentRowMut],
        deltas: &mut [StatDelta],
    ) {
        if comp_index != 0 {
            return;
        }
        let prev_now = now_ms.saturating_sub(u64::from(dt_ms));
        match self.0 {
            Mode::NoMod => {}
            Mode::SithBleed => {
                for (row, delta) in rows.iter_mut().zip(deltas.iter_mut()) {
                    let start = u64::from(read_u32_le(&row.bytes, 0).unwrap_or(0));
                    let end = u64::from(read_u32_le(&row.bytes, 4).unwrap_or(12_000));
                    if now_ms >= end {
                        // Re-apply a fresh 12s bleed so ~all characters stay bleeding.
                        write_u32_le(&mut row.bytes, 0, now_ms as u32);
                        write_u32_le(&mut row.bytes, 4, (now_ms + 12_000) as u32);
                    } else if now_ms > start
                        && (now_ms - start) / 1000 > prev_now.saturating_sub(start) / 1000
                    {
                        delta.vitality = -400;
                    }
                }
            }
            Mode::ChurnEveryTick => {
                for row in rows.iter_mut() {
                    let mut x = u64::from(read_u32_le(&row.bytes, 0).unwrap_or(0))
                        .wrapping_add(1)
                        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                        ^ u64::from(row.entity).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                    for word in 0..8 {
                        x ^= x >> 30;
                        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                        x ^= x >> 27;
                        x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
                        x ^= x >> 31;
                        write_u32_le(&mut row.bytes, word * 4, x as u32);
                    }
                }
            }
            Mode::ChurnOncePerSec => {
                if now_ms / 1000 > prev_now / 1000 {
                    for row in rows.iter_mut() {
                        let mut x = u64::from(read_u32_le(&row.bytes, 0).unwrap_or(0))
                            .wrapping_add(1)
                            .wrapping_mul(0x9E37_79B9_7F4A_7C15)
                            ^ u64::from(row.entity).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                        for word in 0..8 {
                            x ^= x >> 30;
                            x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
                            x ^= x >> 27;
                            x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
                            x ^= x >> 31;
                            write_u32_le(&mut row.bytes, word * 4, x as u32);
                        }
                    }
                }
            }
        }
    }
}

impl ModHooks for BenchMods {
    fn hooks(&self) -> Hooks {
        let mut hooks = Hooks {
            components: vec![self.desc.clone()],
            ..Default::default()
        };
        hooks
            .component_tick
            .insert(
                HookKey {
                    priority: 0,
                    mod_index: 0,
                    entry: 0,
                },
                Box::new(BenchTick(self.mode)),
            )
            .expect("insert bench tick");
        hooks
    }

    fn digest(&self) -> [u8; 32] {
        [0x42; 32]
    }

    fn components(&self) -> &[ComponentDescriptor] {
        std::slice::from_ref(&self.desc)
    }
}

/// Runs a 3-player LAN session in proving ground, attaching the mod component
/// row to every living entity right at start (via a custom `Scenario` wrapping
/// `Determinism`) and returning `(mean_down_kbps, max_down_kbps, frags_per_frame, single_mtu_pct, check_failures)`.
fn measure_case(
    name: &str,
    use_ground: bool,
    wanderers: u32,
    seconds: u64,
    mode: Mode,
) -> (f64, f64, f64, f64, u64, usize) {
    let lan = sessions::determinism(1)
        .into_iter()
        .find(|s| s.setup.name == "lan")
        .expect("lan setup")
        .setup;
    let pinned = sim::determinism::Setup::pinned();
    let world_cfg = sim::determinism::Setup {
        world: sim::WorldConfig {
            seats: 3,
            wanderers,
            ..pinned.world
        },
        ..pinned
    };
    let setup = probes::Setup {
        name: name.into(),
        seconds,
        ..lan
    };
    let mut inner = probes::Determinism::new(u64::MAX).with_setup(world_cfg);
    if !matches!(mode, Mode::NoMod) {
        let mods = BenchMods::new(mode);
        inner = inner.with_mods(Arc::clone(&mods) as Arc<dyn ModHooks>);
    }
    if use_ground {
        inner = inner.in_ground();
    }

    struct Seeded {
        inner: probes::Determinism,
        mode: Mode,
        seeded_rows: usize,
    }
    impl probes::Scenario for Seeded {
        fn start(&mut self) -> (sim::SimWorld, sim::Level, net::session::LevelRequest) {
            let (mut world, level, req) = self.inner.start();
            let snap = world.snapshot();
            if matches!(self.mode, Mode::NoMod) {
                return (world, level, req);
            }
            let row_len = match self.mode {
                Mode::NoMod | Mode::SithBleed => 8,
                Mode::ChurnEveryTick | Mode::ChurnOncePerSec => 32,
            };
            self.seeded_rows = snap.entities.len();
            for (idx, entity) in snap.entities.iter().enumerate() {
                let mut buf = vec![0u8; row_len];
                match self.mode {
                    Mode::NoMod => {}
                    Mode::SithBleed => {
                        write_u32_le(&mut buf, 0, 0);
                        write_u32_le(&mut buf, 4, 12_000 + (idx as u32 % 10) * 100);
                    }
                    Mode::ChurnEveryTick | Mode::ChurnOncePerSec => {
                        write_u32_le(&mut buf, 0, entity.id.0);
                    }
                }
                world.mod_components_mut().set(0, entity.id, buf);
            }
            (world, level, req)
        }
        fn command(
            &mut self,
            seat: sim::Seat,
            tick: u64,
            view: Option<&sim::Snapshot>,
        ) -> Option<sim::Command> {
            self.inner.command(seat, tick, view)
        }
        fn level(&mut self, request: &net::session::LevelRequest) -> Result<sim::Level, String> {
            self.inner.level(request)
        }
        fn plan(&mut self, request: &net::session::InstallRequest) -> Result<sim::Level, String> {
            self.inner.plan(request)
        }
        fn install_after(
            &mut self,
            snapshot: &sim::Snapshot,
        ) -> Option<net::session::InstallRequest> {
            self.inner.install_after(snapshot)
        }
    }

    let mut scenario = Seeded {
        inner,
        mode,
        seeded_rows: 0,
    };
    let report = probes::run(&mut scenario, &setup);
    let check_failures: u64 = report.clients.iter().map(|c| c.stats.check_failures).sum();
    let budget_warnings = report
        .events
        .iter()
        .filter(|e| e.contains("component budget warning"))
        .count();
    let down_kbps: Vec<f64> = report.clients.iter().map(|c| c.down_bps / 1024.0).collect();
    let mean_down = down_kbps.iter().sum::<f64>() / down_kbps.len().max(1) as f64;
    let max_down = down_kbps.iter().copied().fold(0.0f64, f64::max);
    let total_snaps: u64 = report
        .server
        .connections
        .iter()
        .map(|c| c.stats.snapshots)
        .sum();
    let total_frags: u64 = report
        .server
        .connections
        .iter()
        .map(|c| c.stats.fragments)
        .sum();
    let total_rel: u64 = report
        .server
        .connections
        .iter()
        .map(|c| c.stats.reliable_deltas)
        .sum();
    let single_mtu_snaps = total_snaps.saturating_sub(total_frags);
    let single_mtu_pct = 100.0 * single_mtu_snaps as f64 / total_snaps.max(1) as f64;
    let frags_per_frame = (total_snaps + total_frags) as f64 / total_snaps.max(1) as f64;
    println!(
        "[{name}] seeded_rows={} down_mean={mean_down:.2} KB/s down_max={max_down:.2} KB/s \
         snaps={total_snaps} frag_snaps={total_frags} rel_deltas={total_rel} avg_frags/frame={frags_per_frame:.2} \
         single_datagram={single_mtu_pct:.1}% budget_warnings={budget_warnings} check_failures={check_failures}",
        scenario.seeded_rows
    );
    (
        mean_down,
        max_down,
        frags_per_frame,
        single_mtu_pct,
        check_failures,
        budget_warnings,
    )
}

/// Phase 2B.4 Step 7: 3-player fight (`seats: 3, wanderers: 4`) with Sith Bleed
/// active stays within the 20 KB/s downlink budget and >95% single-MTU frames.
#[test]
fn net_bandwidth_budget_with_sith_bleed() {
    approved_tests::init_stage_plugins();
    let (mean_down, max_down, _frags, single_mtu_pct, check_failures, _) =
        measure_case("sith_bleed_3p_fight", true, 4, 15, Mode::SithBleed);
    assert_eq!(check_failures, 0, "all rebuilt snapshots pass check");
    assert!(
        max_down <= 20.0,
        "Sith Bleed 3-player fight downlink {max_down:.2} KB/s exceeded 20 KB/s budget (mean {mean_down:.2} KB/s)"
    );
    assert!(
        single_mtu_pct >= 95.0,
        "Sith Bleed 3-player fight single-MTU ratio {single_mtu_pct:.1}% below 95%"
    );
}

/// Phase 2B.4 Step 1: empirical measurement across the three required scenarios.
#[test]
fn measure_phase2b4_bandwidth_cases() {
    approved_tests::init_stage_plugins();
    let (_, _, _, _, cf0a, _) = measure_case("baseline_20chars", false, 17, 10, Mode::NoMod);
    assert_eq!(cf0a, 0);
    let (_, _, _, _, cf1, _) =
        measure_case("case1_sith_bleed_20chars", false, 17, 10, Mode::SithBleed);
    assert_eq!(cf1, 0);
    let (_, _, _, _, cf0b, _) = measure_case("baseline_160chars", false, 157, 5, Mode::NoMod);
    assert_eq!(cf0b, 0);
    let (_, _, _, _, cf2, warn2) = measure_case(
        "case2_160chars_32b_every_tick",
        false,
        157,
        5,
        Mode::ChurnEveryTick,
    );
    assert_eq!(cf2, 0);
    assert!(
        warn2 > 0,
        "160 chars x 32 B changing every tick must fire server budget warning"
    );
    let (_, _, _, _, cf3, _) = measure_case(
        "case3_160chars_32b_1hz",
        false,
        157,
        10,
        Mode::ChurnOncePerSec,
    );
    assert_eq!(cf3, 0);
}

/// Review finding 5:
/// 1) A large mod section (>1,024 B) that does NOT change must NOT trigger
///    `ModComponentBudget` when another small mod changes on the same frame.
/// 2) Games with more than 4 seats (`single_seat` path) still run the check.
#[test]
fn budget_warning_ignores_unchanged_mods_and_runs_over_four_seats() {
    approved_tests::init_stage_plugins();
    struct TwoModBench {
        descs: Vec<ComponentDescriptor>,
    }
    struct SmallChurnTick;
    impl ComponentTick for SmallChurnTick {
        fn tick_component(
            &self,
            now_ms: u64,
            _dt_ms: u32,
            _comp_index: u16,
            _stride: u16,
            rows: &mut [ComponentRowMut],
            _deltas: &mut [StatDelta],
        ) {
            if let Some(first) = rows.first_mut() {
                write_u32_le(&mut first.bytes, 0, now_ms as u32);
            }
        }
    }
    impl ModHooks for TwoModBench {
        fn hooks(&self) -> Hooks {
            let mut hooks = Hooks {
                components: self.descs.clone(),
                ..Default::default()
            };
            hooks
                .component_tick
                .insert(
                    HookKey {
                        priority: 0,
                        mod_index: 1,
                        entry: 0,
                    },
                    Box::new(SmallChurnTick),
                )
                .expect("insert small tick");
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0x55; 32]
        }
        fn components(&self) -> &[ComponentDescriptor] {
            &self.descs
        }
    }

    let descs = vec![
        ComponentDescriptor {
            mod_id: "large-quiet-mod".into(),
            component_id: "blob".into(),
            size: ComponentSize::Fixed(32),
            sync: ComponentSync::AllPeers,
            mod_index: 0,
            local_index: 0,
        },
        ComponentDescriptor {
            mod_id: "small-active-mod".into(),
            component_id: "tick".into(),
            size: ComponentSize::Fixed(8),
            sync: ComponentSync::AllPeers,
            mod_index: 1,
            local_index: 0,
        },
    ];
    let mods = Arc::new(TwoModBench { descs });
    let lan = sessions::determinism(1)
        .into_iter()
        .find(|s| s.setup.name == "lan")
        .expect("lan setup")
        .setup;
    let pinned = sim::determinism::Setup::pinned();
    let setup = probes::Setup {
        name: "unchanged_large_vs_small_active".into(),
        seconds: 3,
        ..lan.clone()
    };
    let inner = probes::Determinism::new(u64::MAX)
        .with_setup(sim::determinism::Setup {
            world: sim::WorldConfig {
                seats: 3,
                wanderers: 47,
                ..pinned.world
            },
            ..pinned
        })
        .with_mods(Arc::clone(&mods) as Arc<dyn ModHooks>);

    struct SeedTwo {
        inner: probes::Determinism,
    }
    impl probes::Scenario for SeedTwo {
        fn start(&mut self) -> (sim::SimWorld, sim::Level, net::session::LevelRequest) {
            let (mut world, level, req) = self.inner.start();
            let snap = world.snapshot();
            // 50 chars x 32 B = 1,600 B (>1,024 B) in `large-quiet-mod` (never changes).
            for entity in &snap.entities {
                world.mod_components_mut().set(0, entity.id, vec![0x33; 32]);
            }
            // 1 char x 8 B in `small-active-mod` (changes every tick).
            world
                .mod_components_mut()
                .set(1, snap.entities[0].id, vec![0; 8]);
            (world, level, req)
        }
        fn command(
            &mut self,
            seat: sim::Seat,
            tick: u64,
            view: Option<&sim::Snapshot>,
        ) -> Option<sim::Command> {
            self.inner.command(seat, tick, view)
        }
        fn level(&mut self, request: &net::session::LevelRequest) -> Result<sim::Level, String> {
            self.inner.level(request)
        }
        fn plan(&mut self, request: &net::session::InstallRequest) -> Result<sim::Level, String> {
            self.inner.plan(request)
        }
        fn install_after(
            &mut self,
            snapshot: &sim::Snapshot,
        ) -> Option<net::session::InstallRequest> {
            self.inner.install_after(snapshot)
        }
    }

    let report = probes::run(&mut SeedTwo { inner }, &setup);
    let quiet_warns = report
        .events
        .iter()
        .filter(|e| e.contains("large-quiet-mod"))
        .count();
    assert_eq!(
        quiet_warns, 0,
        "unchanged large mod must not trigger ModComponentBudget warnings: {:?}",
        report.events
    );

    // 5 seats (> 4, taking the `single_seat` path) with a mod changing > 1,024 B/frame.
    let mods5 = BenchMods::new(Mode::ChurnEveryTick);
    let inner5 = probes::Determinism::new(u64::MAX)
        .with_setup(sim::determinism::Setup {
            world: sim::WorldConfig {
                seats: 5,
                wanderers: 45,
                ..pinned.world
            },
            ..pinned
        })
        .with_mods(Arc::clone(&mods5) as Arc<dyn ModHooks>);
    struct SeedFive {
        inner: probes::Determinism,
    }
    impl probes::Scenario for SeedFive {
        fn start(&mut self) -> (sim::SimWorld, sim::Level, net::session::LevelRequest) {
            let (mut world, level, req) = self.inner.start();
            let snap = world.snapshot();
            for entity in &snap.entities {
                let mut buf = vec![0u8; 32];
                write_u32_le(&mut buf, 0, entity.id.0);
                world.mod_components_mut().set(0, entity.id, buf);
            }
            (world, level, req)
        }
        fn command(
            &mut self,
            seat: sim::Seat,
            tick: u64,
            view: Option<&sim::Snapshot>,
        ) -> Option<sim::Command> {
            self.inner.command(seat, tick, view)
        }
        fn level(&mut self, request: &net::session::LevelRequest) -> Result<sim::Level, String> {
            self.inner.level(request)
        }
        fn plan(&mut self, request: &net::session::InstallRequest) -> Result<sim::Level, String> {
            self.inner.plan(request)
        }
        fn install_after(
            &mut self,
            snapshot: &sim::Snapshot,
        ) -> Option<net::session::InstallRequest> {
            self.inner.install_after(snapshot)
        }
    }
    let setup5 = probes::Setup {
        name: "five_seats_budget_warning".into(),
        seconds: 3,
        ..lan
    };
    let report5 = probes::run(&mut SeedFive { inner: inner5 }, &setup5);
    let warns5 = report5
        .events
        .iter()
        .filter(|e| e.contains("component budget warning"))
        .count();
    assert!(
        warns5 > 0,
        "games with >4 seats must still emit ModComponentBudget warnings"
    );
}
