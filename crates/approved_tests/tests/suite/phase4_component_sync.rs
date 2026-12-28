//! Phase 4 PR 4.2 tests: Arc-cached `EncodedSection`, per-entity `EntityPart.mods`
//! (`OP_MOD_XOR = 6`, `OP_NEW_MOD = 7`), `Stage::ModMirror` manifest validation
//! and deterministic staggered mirroring, and the 4-RTT WAN single-MTU matrix.

use std::sync::Arc;

use net::codec::{CodecError, Stepped, decode_frame, encode_frame};
use net::netem::Conditions;
use net::session::{probes, sessions};
use sim::components::{
    CorruptSection, ModComponentTables, empty_entity_mods, verify_parts_components,
};
use sim::hooks::{
    ComponentDescriptor, ComponentMirrorRule, ComponentRowMut, ComponentSize, ComponentSync,
    ComponentTick, HookKey, Hooks, ModHooks, StatDelta, read_u32_le, write_u32_le,
};
use sim::{Level, SimId, SimWorld, Snapshot, StepReason, TickInput, WorldConfig};

fn descriptor(
    mod_id: &str,
    component_id: &str,
    size: ComponentSize,
    sync: ComponentSync,
    mod_index: u32,
    local_index: u16,
) -> ComponentDescriptor {
    ComponentDescriptor {
        mod_id: mod_id.into(),
        component_id: component_id.into(),
        size,
        sync,
        mod_index,
        local_index,
    }
}

#[test]
fn arc_cached_encoded_section_only_reencodes_on_real_mutation() {
    approved_tests::init_stage_plugins();
    let mut tables = ModComponentTables::new(vec![descriptor(
        "cache-mod",
        "state",
        ComponentSize::Fixed(8),
        ComponentSync::AllPeers,
        0,
        0,
    )]);
    assert!(tables.cached_section(0).is_none());
    assert_eq!(tables.generation(0), 0);

    let e1 = SimId(10);
    let e2 = SimId(20);
    tables.set(0, e1, vec![1; 8]);
    tables.set(0, e2, vec![2; 8]);
    let gen_after_seed = tables.generation(0);
    assert_eq!(gen_after_seed, 2);

    let s1 = tables.cached_section(0).expect("non-empty section");
    let s2 = tables.cached_section(0).expect("cached section");
    assert!(
        Arc::ptr_eq(&s1, &s2),
        "repeated calls must share the same Arc"
    );

    // No-op writes (`set`, `set_slice`, and unchanged `commit_tick_rows_slice`)
    // must NOT bump generation or invalidate the Arc cache.
    tables.set(0, e1, vec![1; 8]);
    tables.set_slice(0, e2, &[2; 8]);
    let mut scratch = Vec::new();
    tables.copy_rows_for_tick_into(0, &mut scratch);
    tables.commit_tick_rows_slice(0, &mut scratch);
    assert_eq!(tables.generation(0), gen_after_seed);
    let s3 = tables.cached_section(0).expect("still cached");
    assert!(Arc::ptr_eq(&s1, &s3));

    // Real mutation bumps generation and refreshes both Arc and digest.
    scratch[0].bytes[0] = 99;
    tables.commit_tick_rows_slice(0, &mut scratch);
    assert_eq!(tables.generation(0), gen_after_seed + 1);
    let s4 = tables.cached_section(0).expect("re-encoded");
    assert!(!Arc::ptr_eq(&s1, &s4));
    assert_ne!(s1.digest, s4.digest);
}

#[test]
fn entity_part_mods_preserve_hash_parity_and_corruption_attribution() {
    approved_tests::init_stage_plugins();
    struct SingleComp(ComponentDescriptor);
    impl ModHooks for SingleComp {
        fn hooks(&self) -> Hooks {
            Hooks {
                components: vec![self.0.clone()],
                ..Default::default()
            }
        }
        fn digest(&self) -> [u8; 32] {
            [0x42; 32]
        }
        fn components(&self) -> &[ComponentDescriptor] {
            std::slice::from_ref(&self.0)
        }
    }

    // 1. Unmodded snapshot: zero entity.mods allocs, exact Parts::hash == Snapshot::hash.
    let (level, unmodded_snap) = sim_probes::timing::crowd(16, false, 0);
    let unmodded_parts = unmodded_snap.split();
    assert_eq!(unmodded_parts.hash(), unmodded_snap.hash());
    let empty = empty_entity_mods();
    for ent in &unmodded_parts.entities {
        assert!(Arc::ptr_eq(&ent.mods, &empty));
    }
    assert_eq!(
        Snapshot::join(&unmodded_parts).expect("join"),
        unmodded_snap
    );

    // 2. Modded snapshot: all 4 Stepped paths match Snapshot::hash, and single-entity
    // mutation produces a tiny delta instead of re-sending every entity's mod rows.
    let desc = descriptor(
        "bleed-mod",
        "bleed",
        ComponentSize::Fixed(16),
        ComponentSync::AllPeers,
        0,
        0,
    );
    let mod_level = level.clone().with_mods(Some(Arc::new(SingleComp(desc))));
    let mut world = SimWorld::from_snapshot(&unmodded_snap, mod_level).expect("modded world");
    let ids: Vec<SimId> = unmodded_snap.entities.iter().map(|e| e.id).collect();
    for (i, &id) in ids.iter().enumerate() {
        world
            .mod_components_mut()
            .set(0, id, vec![(i as u8).wrapping_add(1); 16]);
    }
    let snap_a = world.snapshot();
    let step_new = Stepped::new(&snap_a);
    let (step_hashed, hashed) = Stepped::new_hashed(&snap_a);
    let step_shared = Stepped::shared(Arc::new(snap_a.clone()));
    let step_beside = Stepped::beside(Arc::new(snap_a.clone()), None);
    assert_eq!(hashed, snap_a.hash());
    assert_eq!(step_new.parts().hash(), snap_a.hash());
    assert_eq!(step_hashed.parts().hash(), snap_a.hash());
    assert_eq!(step_shared.parts().hash(), snap_a.hash());
    assert_eq!(step_beside.parts().hash(), snap_a.hash());
    assert_eq!(
        Snapshot::join(step_new.parts()).expect("join modded"),
        snap_a
    );

    // Mutate only 1 of 16 entities' mod rows and advance 1 tick.
    world.mod_components_mut().set(0, ids[0], vec![0xAA; 16]);
    let snap_b = sim::step(
        &mut world,
        1,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );
    let step_b = Stepped::new(&snap_b);
    let mut frame = Vec::new();
    encode_frame(0, &step_b, Some(&step_new), &mut frame);
    let rebuilt = decode_frame(&frame, Some(step_new.parts())).expect("decode delta");
    assert_eq!(*rebuilt.snapshot, snap_b);

    // Corrupting an entity's `mods` payload triggers `CodecError::Check` naming the exact section.
    let mut corrupt_base = (*step_new.parts()).clone();
    let mut mutated = corrupt_base.entities[0].mods.to_vec();
    *mutated.last_mut().expect("non-empty entity mods") ^= 0xFF;
    corrupt_base.entities[0].mods = Arc::from(mutated);
    assert_eq!(
        verify_parts_components(&corrupt_base.mod_components, &corrupt_base.entities),
        vec![CorruptSection {
            mod_id: "bleed-mod".into(),
            component_id: "bleed".into(),
        }]
    );
    let err = decode_frame(&frame, Some(&corrupt_base)).expect_err("corrupt entity mods must fail");
    match err {
        CodecError::Check {
            corrupt_components, ..
        } => {
            assert_eq!(
                corrupt_components,
                vec![CorruptSection {
                    mod_id: "bleed-mod".into(),
                    component_id: "bleed".into(),
                }]
            );
        }
        other => panic!("expected CodecError::Check, got {other:?}"),
    }
}

#[test]
fn mod_mirror_manifest_validation_and_deterministic_stagger() {
    approved_tests::init_stage_plugins();
    let valid_toml = r#"
[mod]
id = "mirror-test"
name = "Mirror Test"
version = "0.1.0"
game = "tsl"
engine_api = "0.1"

[capabilities]
components = true

[components.internal]
size = 8
sync = "authority_only"

[components.hud]
size = 8
sync = "all_peers"
mirror = { from = "internal", every_ms = 80 }
"#;
    let parsed = record::ModManifest::from_toml(valid_toml).expect("valid mirror manifest");
    let hud = parsed
        .components
        .iter()
        .find(|c| c.id == "hud")
        .expect("hud component");
    let mirror = hud.mirror.as_ref().expect("mirror spec");
    assert_eq!(mirror.from, "internal");
    assert_eq!(mirror.every_ms, 80);

    // Mirror on `authority_only` is refused.
    let on_auth = valid_toml.replace(
        "sync = \"all_peers\"\nmirror = { from = \"internal\", every_ms = 80 }",
        "sync = \"authority_only\"\nmirror = { from = \"internal\", every_ms = 80 }",
    );
    assert!(record::ModManifest::from_toml(&on_auth).is_err());

    // Mirror with mismatched size is refused.
    let bad_size = valid_toml.replace("[components.hud]\nsize = 8", "[components.hud]\nsize = 16");
    assert!(record::ModManifest::from_toml(&bad_size).is_err());

    // Mirror on a mod declaring predicted `kjk_move_tick` is hard-refused.
    let with_predicted = format!(
        "{}\n[wasm]\nmodule = \"m.wasm\"\n[wasm.hooks]\nkjk_move_tick = 0\n",
        valid_toml.replace("components = true", "components = true\nwasm = true")
    );
    let err = record::ModManifest::from_toml(&with_predicted)
        .expect_err("mirror on predicted hook mod must be refused");
    assert!(err.contains("predicted"), "{err}");

    // Deterministic execution in `Stage::ModMirror`:
    struct MirrorMods {
        descs: Vec<ComponentDescriptor>,
        mirrors: Vec<ComponentMirrorRule>,
    }
    impl ModHooks for MirrorMods {
        fn hooks(&self) -> Hooks {
            Hooks {
                components: self.descs.clone(),
                mirrors: self.mirrors.clone(),
                ..Default::default()
            }
        }
        fn digest(&self) -> [u8; 32] {
            [0x43; 32]
        }
        fn components(&self) -> &[ComponentDescriptor] {
            &self.descs
        }
        fn mirrors(&self) -> &[ComponentMirrorRule] {
            &self.mirrors
        }
    }

    let descs = vec![
        descriptor(
            "mirror-test",
            "internal",
            ComponentSize::Fixed(8),
            ComponentSync::AuthorityOnly,
            0,
            0,
        ),
        descriptor(
            "mirror-test",
            "hud",
            ComponentSize::Fixed(8),
            ComponentSync::AllPeers,
            0,
            1,
        ),
    ];
    let mirrors = vec![ComponentMirrorRule {
        mod_index: 0,
        from_local: 0,
        to_local: 1,
        every_ms: 80, // 80 ms / 8 ms = 10 ticks period
    }];
    let (base_level, start) = sim_probes::timing::crowd(20, false, 0);
    let level = base_level.with_mods(Some(Arc::new(MirrorMods { descs, mirrors })));
    let mut world = SimWorld::from_snapshot(&start, level).expect("mirror world");
    let ids: Vec<SimId> = start.entities.iter().map(|e| e.id).collect();
    for &id in &ids {
        let mut payload = vec![0u8; 8];
        write_u32_le(&mut payload, 0, id.0);
        write_u32_le(&mut payload, 4, 777);
        world.mod_components_mut().set(0, id, payload);
    }

    // After 1 tick, some entities mirrored (staggered), not all 20 at once.
    let s1 = sim::step(
        &mut world,
        1,
        &TickInput::default(),
        8,
        StepReason::Authority,
    );
    assert_eq!(s1.split().hash(), s1.hash());
    let mirrored_after_1 = world.mod_components().table_len(1);
    assert!(
        mirrored_after_1 < ids.len(),
        "staggered mirror should spread 20 entities across 10 ticks, got {mirrored_after_1} on tick 1"
    );

    // After a full 10-tick period, ALL 20 entities have mirrored identically.
    let mut last = s1;
    for tick in 2..=10 {
        last = sim::step(
            &mut world,
            tick,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
    }
    assert_eq!(world.mod_components().table_len(1), ids.len());
    assert_eq!(last.split().hash(), last.hash());
    for &id in &ids {
        let row = world.mod_components().get(1, id).expect("mirrored row");
        assert_eq!(read_u32_le(row, 0), Some(id.0));
        assert_eq!(read_u32_le(row, 4), Some(777));
    }

    // Removing from source propagates on the entity's next staggered tick.
    world.mod_components_mut().remove(0, ids[0]);
    for tick in 11..=20 {
        last = sim::step(
            &mut world,
            tick,
            &TickInput::default(),
            8,
            StepReason::Authority,
        );
    }
    assert_eq!(world.mod_components().get(1, ids[0]), None);
    assert_eq!(last.split().hash(), last.hash());
}

#[test]
fn crowded_modded_four_rtt_wan_matrix_stays_single_mtu_with_zero_check_failures() {
    approved_tests::init_stage_plugins();
    struct ChurnMods {
        desc: ComponentDescriptor,
    }
    struct ChurnTick;
    impl ComponentTick for ChurnTick {
        fn tick_component(
            &self,
            _now_ms: u64,
            _dt_ms: u32,
            comp_index: u16,
            _stride: u16,
            rows: &mut [ComponentRowMut],
            _deltas: &mut [StatDelta],
        ) {
            if comp_index != 0 {
                return;
            }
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
    impl ModHooks for ChurnMods {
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
                    Box::new(ChurnTick),
                )
                .expect("insert tick hook");
            hooks
        }
        fn digest(&self) -> [u8; 32] {
            [0x44; 32]
        }
        fn components(&self) -> &[ComponentDescriptor] {
            std::slice::from_ref(&self.desc)
        }
    }

    struct SeedCrowd {
        inner: probes::Determinism,
    }
    impl probes::Scenario for SeedCrowd {
        fn start(&mut self) -> (SimWorld, Level, net::session::LevelRequest) {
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
            view: Option<&Snapshot>,
        ) -> Option<sim::Command> {
            self.inner.command(seat, tick, view)
        }
        fn level(&mut self, request: &net::session::LevelRequest) -> Result<Level, String> {
            self.inner.level(request)
        }
        fn plan(&mut self, request: &net::session::InstallRequest) -> Result<Level, String> {
            self.inner.plan(request)
        }
        fn install_after(&mut self, snapshot: &Snapshot) -> Option<net::session::InstallRequest> {
            self.inner.install_after(snapshot)
        }
    }

    let mods = Arc::new(ChurnMods {
        desc: descriptor(
            "churn-wan",
            "state",
            ComponentSize::Fixed(32),
            ComponentSync::AllPeers,
            0,
            0,
        ),
    });
    let lan = sessions::determinism(1)
        .into_iter()
        .find(|s| s.setup.name == "lan")
        .expect("lan setup")
        .setup;
    let pinned = sim::determinism::Setup::pinned();

    // 4-RTT WAN matrix (0 / 50 / 100 / 150 ms) on a 2-seat 60-entity crowded modded world.
    for rtt_ms in [0u64, 50, 100, 150] {
        let mut setup = probes::Setup {
            name: format!("pr42_wan_{rtt_ms}ms"),
            seconds: 3,
            ..lan.clone()
        };
        if rtt_ms > 0 {
            let half_us = (rtt_ms * 1_000) / 2;
            setup.conditions = Conditions {
                delay_us: half_us,
                jitter_us: half_us / 10,
                loss_ppm: 5_000, // 0.5% packet loss
                ..Conditions::default()
            };
        }
        let inner = probes::Determinism::new(u64::MAX)
            .with_setup(sim::determinism::Setup {
                world: WorldConfig {
                    seats: 2,
                    wanderers: 58,
                    ..pinned.world
                },
                ..pinned
            })
            .with_mods(Arc::clone(&mods) as Arc<dyn ModHooks>);
        let report = probes::run(&mut SeedCrowd { inner }, &setup);
        let check_failures: u64 = report.clients.iter().map(|c| c.stats.check_failures).sum();
        assert_eq!(
            check_failures, 0,
            "WAN {rtt_ms}ms must have 0 CodecError::Check failures: {:?}",
            report.events
        );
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
        assert!(
            total_snaps > 20,
            "WAN {rtt_ms}ms server sent too few snapshots: {total_snaps}"
        );
        assert_eq!(
            total_rel, 0,
            "WAN {rtt_ms}ms crowded modded deltas must not fall back to reliable_deltas"
        );
        // With per-entity EntityPart.mods + interest culling extended to crowded
        // modded `seats <= 4` worlds, frames stay single-MTU (avg_frags ~= 1.00).
        let avg_frags = (total_snaps + total_frags) as f64 / total_snaps.max(1) as f64;
        assert!(
            avg_frags <= 1.05,
            "WAN {rtt_ms}ms avg_frags/frame was {avg_frags:.2} (snaps={total_snaps}, frags={total_frags}); expected <= 1.05"
        );
    }
}
