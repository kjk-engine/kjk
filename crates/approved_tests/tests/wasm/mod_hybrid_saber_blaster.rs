//! Integration suite for Seam B: hybrid single-lightsaber + off-hand blaster
//! pistol pairing (`weapons.pistol.allow_saber_blaster`), per-hand wrapping
//! `Shooting::shots` counter + snapshot bump (`HYBRID_SABER_BLASTER_SHOTS`),
//! and the `samples/mods/saber-blaster-stance` Dynamic Weave sim + view mod.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mod_abi::view::{ViewEntity, ViewFrameInfo, entity_flags};
use record::{ModManifest, ModSimImpact, classify_mod_sim_impact};
use sim::combat::sheet::{Sheet, Weapon};
use sim::hooks::{
    CompRowRef, CompWrite, ComponentDescriptor, ComponentSize, ComponentSync, DamageCtx,
    DamageHook, DamageMod, DeliveryKind, HookKey, HookList, Hooks, PendingModNotice, SourceKind,
};
use sim::{Command, Seat, SimWorld, StepReason, TickInput, WorldConfig, holds, inventory};
use wasm_host::{
    CompiledView, Guest, GuestHandle, Host, ViewFrameInput, ViewGuest, ViewGuestConfig,
    ViewStepResult, WasmDamageHook, validate, validate_view,
};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/")
        .parent()
        .expect("repo root")
        .to_path_buf()
}

fn mod_dir(id: &str) -> PathBuf {
    repo_root().join("samples").join("mods").join(id)
}

fn single_saber_weapon() -> Weapon {
    Weapon::plain(8, 2, 8, (2, 2), 1 << 9, [0; 3])
}

fn double_saber_weapon() -> Weapon {
    Weapon::plain(9, 2, 10, (2, 2), 1 << 9, [0; 3])
}

fn blaster_pistol_weapon() -> Weapon {
    Weapon::plain(12, 1, 6, (1, 2), 1 << 9, [0; 3])
}

fn blaster_rifle_weapon() -> Weapon {
    Weapon::plain(20, 1, 8, (1, 2), 1 << 9, [0; 3])
}

#[test]
fn hybrid_saber_blaster_pairing_firing_and_dynamic_weave() {
    approved_tests::init_stage_plugins();
    let dir = mod_dir("saber-blaster-stance");
    let manifest = ModManifest::from_file(&dir.join("mod.toml")).expect("parse manifest");
    assert_eq!(manifest.id, "saber-blaster-stance");
    assert_eq!(
        classify_mod_sim_impact(&manifest, &dir, None),
        ModSimImpact::SimAffecting
    );

    let saber = single_saber_weapon();
    let staff = double_saber_weapon();
    let pistol = blaster_pistol_weapon();
    let rifle = blaster_rifle_weapon();

    // Vanilla pairing rejects [Lightsaber, Blaster]; rulebook opt-in accepts it.
    assert!(!inventory::pairs(&saber, &pistol));
    assert!(inventory::pairs_with(&saber, &pistol, true));
    // Two-handed rifle or double-bladed saber still cannot pair in hybrid mode.
    assert!(!inventory::pairs_with(&staff, &pistol, true));
    assert!(!inventory::pairs_with(&saber, &rifle, true));

    // Verify `Sheet::hybrid_offhand_blaster` and `wield_number() == 2`.
    let mut sheet = Sheet::commoner();
    sheet.weapons[0] = Some(saber);
    sheet.weapons[1] = Some(pistol);
    assert!(sheet.hybrid_offhand_blaster().is_some());
    assert_eq!(sheet.wield_number(), 2);

    // Build sim & view WASMs on demand (skips WASM portion only if wasm32 target is absent).
    let Some(sim_bytes) =
        approved_tests::saber_blaster_stance_sim_module(env!("CARGO_TARGET_TMPDIR"))
    else {
        return;
    };
    let Some(view_bytes) =
        approved_tests::saber_blaster_stance_view_module(env!("CARGO_TARGET_TMPDIR"))
    else {
        return;
    };

    let mut book = rules::RuleBook::defaults();
    assert!(
        !book.weapons.pistol.allow_saber_blaster,
        "allow_saber_blaster must default to false for vanilla parity"
    );
    book.weapons.pistol.allow_saber_blaster = true;

    let host = Host::with_cache(None).expect("wasm host");
    let validated_sim = validate("saber-blaster-stance", &sim_bytes).expect("validate sim wasm");
    let sim_guest = GuestHandle::new(
        Guest::load_with(&host, &validated_sim, &[]).expect("load saber-blaster-stance sim wasm"),
    );

    let mut damage_hooks: HookList<dyn DamageHook> = HookList::new();
    damage_hooks
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(WasmDamageHook::new(&sim_guest).expect("damage hook")),
        )
        .expect("insert damage hook");

    let components = vec![ComponentDescriptor {
        mod_index: 0,
        mod_id: "saber-blaster-stance".into(),
        local_index: 0,
        component_id: "weave".into(),
        size: ComponentSize::Fixed(12),
        sync: ComponentSync::AllPeers,
    }];
    let level = approved_tests::arena();
    let mut world = SimWorld::new_with_rules(
        WorldConfig {
            seed: 42,
            seats: 1,
            wanderers: 0,
            sheet,
            ..WorldConfig::one_seat()
        },
        level,
        Arc::new(book),
    )
    .expect("create hybrid world");
    world.set_hooks(Hooks {
        damage: damage_hooks,
        components,
        ..Hooks::default()
    });

    // Draw weapons on tick 1 (`Action::Holster`), then step holding FEAT (R key)
    // without ALT_ATTACK (RMB block) -> off-hand pistol fires!
    let mut fired_bolts = 0usize;
    let mut off_shots_counter = 0u8;
    let mut draw_input = TickInput::default();
    draw_input.act(Seat(0), sim::action::Action::Holster);
    let _ = sim::step(&mut world, 1, &draw_input, 8, StepReason::Authority);

    let mut input = TickInput::default();
    input.insert(
        Seat(0),
        Command {
            holds: holds::FEAT,
            ..Command::default()
        },
    );
    for tick in 2..=30u64 {
        let snap = sim::step(&mut world, tick, &input, 8, StepReason::Authority);
        fired_bolts += snap.entities.iter().filter(|e| e.missile.is_some()).count();
        if let Some(me) = snap.own(Seat(0))
            && let Some(f) = me.fighter
        {
            off_shots_counter = off_shots_counter.max(f.shooting.shots[1]);
        }
    }
    assert!(
        off_shots_counter >= 1,
        "hybrid off-hand blaster must increment Shooting::shots[1], got {off_shots_counter}"
    );
    assert!(
        fired_bolts >= 1,
        "hybrid off-hand blaster must spawn a live bolt in SimWorld"
    );

    // Verify Dynamic Weave WASM damage hook directly:
    // Hit 1 (Lightsaber) -> primes target (1000 permille) and writes 8-byte weave comp.
    // Hit 2 (Blaster) -> consumes prime (+35% = 1350 permille), primes for saber, emits notice tag 1.
    // Hit 3 (Lightsaber) -> consumes prime (+30% = 1300 permille), primes for blaster, emits notice tag 2.
    let guest2 = GuestHandle::new(
        Guest::load_with(&host, &validated_sim, &[]).expect("load second guest instance"),
    );
    let hook = WasmDamageHook::new(&guest2).expect("damage hook");
    let mut m1 = DamageMod::default();
    let ctx1 = DamageCtx {
        now_ms: 1000,
        attacker: 1,
        target: 2,
        damage: 1000,
        spell: 0,
        source: SourceKind::Weapon,
        delivery: DeliveryKind::Lightsaber,
        damage_type: 0,
        lasting_count: 0,
        comp_count: 0,
        reserved: 0,
        pad: 0,
    };
    let mut w1: Vec<CompWrite> = Vec::new();
    let mut n1: Vec<PendingModNotice> = Vec::new();
    hook.on_damage_with_components(&ctx1, &[], &[], &mut m1, &mut w1);
    hook.drain_notices(&mut n1);
    assert_eq!(m1.scale_permille, 1000);
    assert_eq!(w1.len(), 1);
    assert!(n1.is_empty());

    let CompWrite::Set {
        bytes: ref w1_bytes,
        ..
    } = w1[0]
    else {
        panic!("expected CompWrite::Set");
    };
    let comp_row = [CompRowRef {
        entity: 2,
        comp_index: 0,
        bytes: w1_bytes.as_slice(),
    }];
    let mut m2 = DamageMod::default();
    let ctx2 = DamageCtx {
        now_ms: 1500,
        delivery: DeliveryKind::Blaster,
        comp_count: 1,
        ..ctx1
    };
    let mut w2: Vec<CompWrite> = Vec::new();
    let mut n2: Vec<PendingModNotice> = Vec::new();
    hook.on_damage_with_components(&ctx2, &[], &comp_row, &mut m2, &mut w2);
    hook.drain_notices(&mut n2);
    assert_eq!(
        m2.scale_permille, 1350,
        "saber-primed blaster hit must deal +35%"
    );
    assert_eq!(n2.len(), 1);
    assert_eq!(n2[0].tag, 1);

    let CompWrite::Set {
        bytes: ref w2_bytes,
        ..
    } = w2[0]
    else {
        panic!("expected CompWrite::Set");
    };
    let comp_row2 = [CompRowRef {
        entity: 2,
        comp_index: 0,
        bytes: w2_bytes.as_slice(),
    }];
    let mut m3 = DamageMod::default();
    let ctx3 = DamageCtx {
        now_ms: 2100,
        delivery: DeliveryKind::Melee,
        comp_count: 1,
        ..ctx1
    };
    let mut w3: Vec<CompWrite> = Vec::new();
    let mut n3: Vec<PendingModNotice> = Vec::new();
    hook.on_damage_with_components(&ctx3, &[], &comp_row2, &mut m3, &mut w3);
    hook.drain_notices(&mut n3);
    assert_eq!(
        m3.scale_permille, 1300,
        "blaster-primed melee/saber hit by same attacker must deal +30%"
    );
    assert_eq!(n3.len(), 1);
    assert_eq!(n3[0].tag, 2);

    // Different attacker must NOT consume attacker 1's prime.
    let mut m_other = DamageMod::default();
    let ctx_other = DamageCtx {
        now_ms: 1500,
        attacker: 99,
        delivery: DeliveryKind::Blaster,
        comp_count: 1,
        ..ctx1
    };
    let mut w_other: Vec<CompWrite> = Vec::new();
    hook.on_damage_with_components(&ctx_other, &[], &comp_row, &mut m_other, &mut w_other);
    assert_eq!(
        m_other.scale_permille, 1000,
        "unrelated attacker must not trigger attacker 1's weave prime"
    );

    // Verify `saber_blaster_stance_view.wasm` reads the synced `weave` component & notice
    // and emits impact burst VFX + HUD bus writes (`weave_active`, `weave_label`).
    let validated_view =
        validate_view("saber-blaster-stance", &view_bytes).expect("validate view wasm");
    let compiled_view = CompiledView::compile(&host, &validated_view).expect("compile view wasm");
    let mut weave_view = ViewGuest::new(
        compiled_view,
        ViewGuestConfig {
            mod_id: "saber-blaster-stance".into(),
            priority: 0,
            load_index: 0,
            components: vec!["saber-blaster-stance:weave".into()],
            notices: vec!["saber-blaster-stance".into()],
            ..Default::default()
        },
    )
    .expect("instantiate saber-blaster view guest");
    let mut comp_map = BTreeMap::new();
    comp_map.insert(
        "saber-blaster-stance:weave".to_string(),
        vec![(2u32, w1_bytes.clone())],
    );
    let view_in = Arc::new(ViewFrameInput {
        sim_tick: 10,
        info: ViewFrameInfo {
            view_ms: 1500,
            dt_secs: 0.016,
            alpha: 1.0,
            own_entity: 1,
            target_entity: 2,
            entity_count: 2,
            flags: 0,
        },
        entities: vec![
            ViewEntity {
                id: 1,
                flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::PARTY,
                pos: [0.0, 0.0, 0.0],
                hp: 10000,
                max_hp: 10000,
                ..Default::default()
            },
            ViewEntity {
                id: 2,
                flags: entity_flags::ALIVE | entity_flags::FIGHTER | entity_flags::HOSTILE,
                pos: [3.0, 0.0, 0.0],
                hp: 8000,
                max_hp: 8000,
                ..Default::default()
            },
        ],
        components: comp_map,
        notices: vec![(
            "saber-blaster-stance".into(),
            1,
            2u32.to_le_bytes().to_vec(),
        )],
        ..Default::default()
    });
    let ViewStepResult::Ok(vout) = weave_view.step(view_in) else {
        panic!("saber-blaster view wasm failed");
    };
    assert_eq!(
        vout.vfx.len(),
        1,
        "weave notice must emit 1 impact burst VFX"
    );
    assert_eq!(
        vout.bus_writes.get("weave_active"),
        Some(&wasm_host::ViewBusValue::Bool(true))
    );
    assert_eq!(
        vout.bus_writes.get("weave_label"),
        Some(&wasm_host::ViewBusValue::Text("BLASTER +35%".into()))
    );

    // Verify `restore_from` sanitizes illegal hybrid pairs when a save is loaded
    // with `allow_saber_blaster = false` (mod disabled).
    let saved_hybrid = world.snapshot();
    let mut vanilla_world = SimWorld::new_with_rules(
        WorldConfig::one_seat(),
        approved_tests::arena(),
        Arc::new(rules::RuleBook::defaults()),
    )
    .expect("vanilla world");
    vanilla_world
        .restore_from(&saved_hybrid, &approved_tests::arena())
        .expect("restore hybrid snapshot into vanilla rulebook");
    let sanitized = vanilla_world.snapshot();
    let player_sheet = sanitized
        .own(Seat(0))
        .and_then(|e| e.sheet)
        .expect("player sheet");
    assert!(
        player_sheet.weapons[1].is_none(),
        "disabled-mod restore must clear illegal off-hand blaster from sheet"
    );
}
