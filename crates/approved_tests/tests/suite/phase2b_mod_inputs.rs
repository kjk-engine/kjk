//! Phase 2B.2: mod inputs, mod actions, pause rules, and ABI versioning.
//!
//! Tests run without game data. WASM guest tests run under `--features wasm`.

use std::sync::{Arc, Mutex};

use sim::action::Action;
use sim::flight::{self, FlightWriter};
use sim::hooks::{
    ActionCtx, CmdKind, EffectCmd, EffectCmds, HookKey, Hooks, ModAction, ModInputRange,
};
use sim::{
    Command, Recorder, Recording, Seat, SimWorld, StepReason, TickInput, TickRate, WorldConfig,
    step,
};

fn manifest_with_inputs(id: &str, name: &str, inputs_toml: &str) -> record::SolvedMod {
    let toml = format!(
        "[mod]\nid = \"{id}\"\nname = \"{name}\"\nversion = \"0.1.0\"\ngame = \"tsl\"\nengine_api = \"0.1\"\n\n[capabilities]\ninputs = true\n\n{inputs_toml}\n"
    );
    let manifest = record::ModManifest::from_toml(&toml).expect("valid mod.toml");
    record::SolvedMod {
        manifest,
        root: std::path::PathBuf::from("."),
        profile_index: None,
    }
}

/// A profile whose mods declare 48 held inputs mounts and assigns bits 16..64
/// in load order then declaration order. A profile declaring 49 held inputs is
/// refused with a message naming the mods. (proposed 2026-12-07, awaiting approval)
#[test]
fn mod_held_input_cap_48_is_enforced_and_names_mods() {
    approved_tests::init_stage_plugins();
    let make_held = |prefix: &str, count: usize| {
        let mut s = String::new();
        for i in 0..count {
            s.push_str(&format!(
                "[inputs.{prefix}_{i}]\nname = \"{prefix} {i}\"\nkind = \"held\"\n"
            ));
        }
        s
    };

    let ok_mods = [
        manifest_with_inputs("mod-alpha", "Mod Alpha", &make_held("a", 20)),
        manifest_with_inputs("mod-beta", "Mod Beta", &make_held("b", 28)),
    ];
    let resolved = session::mod_hooks::resolve_inputs(&ok_mods).expect("48 held inputs mount");
    assert_eq!(resolved.entries.len(), 48);
    assert_eq!(
        resolved.input_ranges,
        vec![
            ModInputRange {
                mod_index: 0,
                start: 16,
                count: 20,
            },
            ModInputRange {
                mod_index: 1,
                start: 36,
                count: 28,
            },
        ]
    );

    let too_many = [
        manifest_with_inputs("mod-alpha", "Mod Alpha", &make_held("a", 20)),
        manifest_with_inputs("mod-beta", "Mod Beta", &make_held("b", 29)),
    ];
    let err = session::mod_hooks::resolve_inputs(&too_many).expect_err("49 held inputs refused");
    assert!(
        err.contains("mod-alpha") && err.contains("mod-beta") && err.contains("48"),
        "expected refusal naming both mods and limit 48, got: {err}"
    );
}

/// `Command::extra` round-trips through snapshot `last_command`, replay
/// recording, flight recorder v3, and varint wire encoding.
/// (proposed 2026-12-07, awaiting approval)
#[test]
fn command_extra_round_trips_across_encodings() {
    approved_tests::init_stage_plugins();
    let extra_bits: u64 = (1u64 << 16) | (1u64 << 37) | (1u64 << 63);
    let level = approved_tests::arena();
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
    let start = world.snapshot();
    let rate = TickRate::default();

    let mut recorder = Recorder::new(rate.hz(), start.clone(), &level, 10, Vec::new());
    let (mut flight, mut flight_bytes) = FlightWriter::new(
        rate.hz(),
        &start,
        &level.id(),
        world.script_state(),
        "test-build",
    );

    let mut tick = TickInput::default();
    tick.insert(
        Seat(0),
        Command {
            forward: 127,
            extra: extra_bits,
            ..Command::default()
        },
    );
    let msec = rate.msec(1);
    let after = step(&mut world, 1, &tick, msec, StepReason::Authority);
    recorder.record(msec, &tick, &after);
    if let Some(chunk) = flight.tick(msec, &tick, &after) {
        flight_bytes.extend_from_slice(&chunk);
    }
    flight_bytes.extend_from_slice(&flight.flush(&after));

    // Snapshot round-trip preserves `Fighter::last_command.extra`.
    let encoded_snap = after.encode();
    let decoded_snap = sim::Snapshot::decode(&encoded_snap).expect("decode snapshot");
    let fighter = decoded_snap
        .entities
        .iter()
        .find_map(|e| e.fighter)
        .expect("fighter");
    assert_eq!(fighter.last_command.extra, extra_bits);

    // Replay round-trip preserves `Command::extra` and matches end hash.
    let encoded_rec = recorder.finish(&after).encode();
    let decoded_rec = Recording::decode(&encoded_rec).expect("decode recording");
    assert_eq!(
        decoded_rec.ticks[0]
            .input
            .get(Seat(0))
            .expect("seat 0")
            .extra,
        extra_bits
    );
    let replayed = decoded_rec.play(&level).expect("replay");
    assert_eq!(replayed.hash(), after.hash());

    // Flight recorder v3 round-trip preserves `Command::extra`.
    let decoded_flight = flight::read(&flight_bytes).expect("decode flight");
    assert_eq!(
        decoded_flight.ticks[0]
            .input
            .get(Seat(0))
            .expect("seat 0")
            .extra,
        extra_bits
    );

    // Varint encoding writes 1 byte for zero and round-trips arbitrary u64.
    let mut w_zero = sim_core::wire::Writer::default();
    let mut w_extra = sim_core::wire::Writer::default();
    w_zero.varint(0);
    w_extra.varint(extra_bits);
    assert_eq!(w_zero.0.len(), 1);
    let mut r = sim_core::wire::ByteReader::new("extra", &w_extra.0);
    assert_eq!(r.varint().expect("varint"), extra_bits);
}

/// `Action::Mod` round-trips up to 64 bytes of payload, refuses payloads over
/// 64 bytes, dispatches on the host, and respects `during_pause` on tactical
/// breaks. (proposed 2026-12-07, awaiting approval)
#[test]
fn mod_action_wire_dispatch_and_pause_rules() {
    approved_tests::init_stage_plugins();
    // 64-byte payload round-trips cleanly via Recording encode/decode.
    let payload64: Vec<u8> = (0u8..64).collect();
    let action = Action::Mod {
        mod_index: 3,
        tag: 42,
        payload: payload64,
    };
    let level = approved_tests::arena();
    let mut world = SimWorld::new(WorldConfig::one_seat(), level.clone()).expect("world");
    let start = world.snapshot();
    let rate = TickRate::default();
    let mut recorder = Recorder::new(rate.hz(), start, &level, 10, Vec::new());
    let mut tick = TickInput::default();
    tick.act(Seat(0), action.clone());
    let msec = rate.msec(1);
    let after = step(&mut world, 1, &tick, msec, StepReason::Authority);
    recorder.record(msec, &tick, &after);
    let encoded_rec = recorder.finish(&after).encode();
    let decoded_rec = Recording::decode(&encoded_rec).expect("decode recording");
    assert_eq!(decoded_rec.ticks[0].input.actions(), &[(Seat(0), action)]);

    // 65-byte payload is refused on Action decode.
    let mut bad = sim_core::wire::Writer::default();
    bad.u8(81); // Action::Mod tag
    bad.u16(0); // mod_index
    bad.u16(1); // tag
    bad.u8(65); // payload len > 64
    bad.bytes(&[0u8; 65]);
    assert!(
        Action::from_bytes(&bad.0).is_err(),
        "payload > 64 bytes must be rejected"
    );

    // Pause rules: `during_pause = false` is blocked during break, `true` passes.
    let mut hooks = Hooks::default();
    hooks.pause_actions.insert((0, 7));
    assert!(sim::party::passes_break_with(
        Seat(0),
        &Action::Mod {
            mod_index: 0,
            tag: 7,
            payload: Vec::new(),
        },
        &hooks,
    ));
    assert!(!sim::party::passes_break_with(
        Seat(0),
        &Action::Mod {
            mod_index: 0,
            tag: 8,
            payload: Vec::new(),
        },
        &hooks,
    ));

    // Host dispatch: `ModAction::on_action` receives only its own mod's input
    // bits shifted down to bit 0, plus the tag and payload.
    type ActionLog = Arc<Mutex<Vec<(u64, u16, Vec<u8>)>>>;
    struct RecordAction(ActionLog);
    impl ModAction for RecordAction {
        fn on_action(&self, ctx: &ActionCtx, payload: &[u8], out: &mut EffectCmds) {
            self.0
                .lock()
                .expect("lock")
                .push((ctx.inputs, ctx.tag, payload.to_vec()));
            let mut cmd = EffectCmd::new(CmdKind::Damage, ctx.actor);
            cmd.amount = 1;
            out.push(cmd);
        }
    }

    let seen_a = Arc::new(Mutex::new(Vec::new()));
    let seen_b = Arc::new(Mutex::new(Vec::new()));
    let mut hooks = Hooks::default();
    hooks.input_ranges.push(ModInputRange {
        mod_index: 0,
        start: 16,
        count: 2,
    });
    hooks.input_ranges.push(ModInputRange {
        mod_index: 1,
        start: 18,
        count: 2,
    });
    hooks
        .action
        .insert(
            HookKey {
                priority: 0,
                mod_index: 0,
                entry: 0,
            },
            Box::new(RecordAction(seen_a.clone())),
        )
        .expect("insert A");
    hooks
        .action
        .insert(
            HookKey {
                priority: 0,
                mod_index: 1,
                entry: 0,
            },
            Box::new(RecordAction(seen_b.clone())),
        )
        .expect("insert B");

    // Mod A has bit 16 set (local bit 0 = 1), Mod B has bit 19 set (local bit 1 = 2).
    let extra = (1u64 << 16) | (1u64 << 19);
    let mut state = sim::script::State::default();
    let mut comps = sim::components::ModComponentTables::default();
    sim::hooks::run_mod_action(
        &hooks,
        0,
        5,
        b"hi",
        script_ncs::vm::ObjectId(1),
        None,
        extra,
        &mut state,
        &mut comps,
        1000,
    );
    assert_eq!(
        seen_a.lock().expect("lock").as_slice(),
        &[(1, 5, b"hi".to_vec())]
    );
    assert!(seen_b.lock().expect("lock").is_empty());

    sim::hooks::run_mod_action(
        &hooks,
        1,
        9,
        b"yo",
        script_ncs::vm::ObjectId(1),
        None,
        extra,
        &mut state,
        &mut comps,
        1000,
    );
    assert_eq!(
        seen_b.lock().expect("lock").as_slice(),
        &[(2, 9, b"yo".to_vec())]
    );
}

/// Controls screen (`KeyMapping` / `KeyEntry`) renders mod section headings as
/// non-interactive headers and rebinds `modkey.<mod>.<input>` entries cleanly.
/// (proposed 2026-12-07, awaiting approval)
#[test]
fn controls_screen_lists_and_rebinds_mod_keys() {
    approved_tests::init_stage_plugins();
    use ui::intent::Intent;
    use ui::screen::Screen;
    use ui::screens::key_mapping::{KeyEntry, KeyMapping};
    use ui::vm::{KeyRow, ViewModel};

    let vm = ViewModel {
        keys: vec![
            KeyRow {
                action: "use".into(),
                label: "Use".into(),
                key: "KeyE".into(),
                movement: false,
                shares: Vec::new(),
                ..Default::default()
            },
            KeyRow {
                action: String::new(),
                label: "Sith Bleed".into(),
                key: String::new(),
                movement: false,
                shares: Vec::new(),
                ..Default::default()
            },
            KeyRow {
                action: "modkey.sith-bleed.cast_bleed".into(),
                label: "Cast Force Bleed".into(),
                key: "KeyO".into(),
                movement: false,
                shares: Vec::new(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };

    let mut page = KeyMapping::new(&vm);
    let mut out = Vec::new();
    page.press("BTN_Filter_Game", &vm, &mut out);
    // The list is sectioned: the game's own section heading (index 0),
    // Use, the mod's heading (index 2), then its key. Activating either
    // heading does nothing.
    page.row("LST_EventList", 0, &vm, &mut out);
    page.row("LST_EventList", 2, &vm, &mut out);
    assert!(out.is_empty(), "section header must not open KeyEntry");
    // Activating the mod key row (index 3) opens KeyEntry for `modkey.sith-bleed.cast_bleed`.
    page.row("LST_EventList", 3, &vm, &mut out);
    assert_eq!(
        out,
        vec![Intent::OpenFor(
            "key_entry",
            "modkey.sith-bleed.cast_bleed".into()
        )]
    );

    // Rebinding to a free key emits `Intent::Setting("modkey.sith-bleed.cast_bleed", "KeyU")`.
    let mut entry = KeyEntry::new("modkey.sith-bleed.cast_bleed", &vm);
    out.clear();
    entry.raw("KeyU", &vm, &mut out);
    assert_eq!(
        out,
        vec![
            Intent::Setting("modkey.sith-bleed.cast_bleed".into(), "KeyU".into()),
            Intent::Close,
        ]
    );
}

#[cfg(feature = "wasm")]
mod wasm_tests {
    use super::*;
    use sim::SimId;
    use sim::combat::saber::{Move, Style};
    use sim::hooks::MoveSite;
    use sim_core::hooks::wasm::{
        ABI_VERSION, EXPORT_ABI_VERSION, EXPORT_INIT, EXPORT_IO, EXPORT_SABER_MOVE,
    };
    use wasm_encoder::{
        CodeSection, ExportKind, ExportSection, Function, FunctionSection, MemArg, MemArgTarget,
        MemorySection, MemoryType, Module, TypeSection, ValType,
    };
    use wasm_host::{Guest, GuestHandle, Host, WasmSaberMove, validate};

    /// Builds a minimal WASM module exporting `kjk_io_buffer`, optional
    /// `kjk_abi_version` (returning `version`), and `kjk_eval_move` that reads
    /// `MoveActor::inputs` (i64 at offset 8) and sets `MoveMod::damage_permille`
    /// to 1500 when bit 0 is set (else leaves it unchanged).
    fn held_move_guest(abi_version: Option<i32>) -> Vec<u8> {
        let mut module = Module::new();
        let mut types = TypeSection::new();
        types.ty().function([], []); // 0: () -> ()
        types.ty().function([], [ValType::I32]); // 1: () -> i32
        types.ty().function([ValType::I32; 4], [ValType::I32]); // 2: hook
        module.section(&types);

        let mut functions = FunctionSection::new();
        functions.function(0); // 0: init_post_load
        functions.function(1); // 1: io_buffer
        functions.function(2); // 2: kjk_eval_move
        if abi_version.is_some() {
            functions.function(1); // 3: kjk_abi_version
        }
        module.section(&functions);

        let mut memories = MemorySection::new();
        memories.memory(MemoryType {
            minimum: 1,
            maximum: Some(2),
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        module.section(&memories);

        let mut exports = ExportSection::new();
        exports.export("memory", ExportKind::Memory, 0);
        exports.export(EXPORT_INIT, ExportKind::Func, 0);
        exports.export(EXPORT_IO, ExportKind::Func, 1);
        exports.export(EXPORT_SABER_MOVE, ExportKind::Func, 2);
        if abi_version.is_some() {
            exports.export(EXPORT_ABI_VERSION, ExportKind::Func, 3);
        }
        module.section(&exports);

        let mut code = CodeSection::new();
        // 0: init_post_load
        let mut f = Function::new([]);
        f.instructions().end();
        code.function(&f);

        // 1: kjk_io_buffer -> 1024
        let mut f = Function::new([]);
        f.instructions().i32_const(1024).end();
        code.function(&f);

        // 2: kjk_eval_move(in_ptr, in_len, out_ptr, out_cap) -> 0
        // Reads u64 at in_ptr + 8 (`MoveActor::inputs`). If (inputs & 1) != 0,
        // writes 1500 to out_ptr + 0 (`MoveMod::damage_permille`).
        let mut f = Function::new([]);
        let inputs_mem = MemArg {
            offset: 8,
            align: 3,
            target: MemArgTarget::Memory(0),
            ordering: None,
        };
        let out_mem = MemArg {
            offset: 0,
            align: 2,
            target: MemArgTarget::Memory(0),
            ordering: None,
        };
        f.instructions()
            .local_get(0)
            .i64_load(inputs_mem)
            .i64_const(1)
            .i64_and()
            .i64_const(0)
            .i64_ne()
            .if_(wasm_encoder::BlockType::Empty)
            .local_get(2)
            .local_get(2)
            .i32_load(out_mem)
            .i32_const(250)
            .i32_add()
            .i32_store(out_mem)
            .end()
            .i32_const(0)
            .end();
        code.function(&f);

        if let Some(ver) = abi_version {
            let mut f = Function::new([]);
            f.instructions().i32_const(ver).end();
            code.function(&f);
        }
        module.section(&code);
        module.finish()
    }

    /// A module without `kjk_abi_version`, or with a mismatched ABI version, is
    /// refused with the message "rebuild this mod with the current kjk".
    /// (proposed 2026-12-07, awaiting approval)
    #[test]
    fn missing_or_wrong_abi_version_is_refused() {
        approved_tests::init_stage_plugins();
        let missing = held_move_guest(None);
        let err = match validate("old-mod", &missing) {
            Ok(_) => panic!("missing kjk_abi_version must be refused"),
            Err(err) => err,
        };
        assert!(
            err.to_string()
                .contains("rebuild this mod with the current kjk"),
            "unexpected error for missing export: {err}"
        );

        let host = Host::with_cache(None).expect("host");
        let wrong = held_move_guest(Some((ABI_VERSION + 99) as i32));
        let validated = validate("stale-mod", &wrong).expect("validates structure");
        let err = match Guest::load(&host, &validated) {
            Ok(_) => panic!("wrong ABI version must be refused"),
            Err(err) => err,
        };
        assert!(
            err.to_string()
                .contains("rebuild this mod with the current kjk"),
            "unexpected error for wrong version: {err}"
        );
    }

    /// Two WASM mods with `held` inputs: holding mod 0's bit (bit 16) makes
    /// mod 0's saber-move hook see bit 0 set (`damage_permille == 1500`), while
    /// mod 1 sees `inputs == 0` and leaves damage untouched. Holding mod 1's
    /// bit (bit 17) triggers only mod 1. (proposed 2026-12-07, awaiting approval)
    #[test]
    fn wasm_held_input_isolation_between_mods() {
        approved_tests::init_stage_plugins();
        let host = Host::with_cache(None).expect("host");
        let bytes = held_move_guest(Some(ABI_VERSION as i32));
        let v0 = validate("mod-0", &bytes).expect("v0");
        let v1 = validate("mod-1", &bytes).expect("v1");
        let h0 = GuestHandle::new(Guest::load(&host, &v0).expect("g0"));
        let h1 = GuestHandle::new(Guest::load(&host, &v1).expect("g1"));

        let mut hooks = Hooks::default();
        hooks.input_ranges.push(ModInputRange {
            mod_index: 0,
            start: 16,
            count: 1,
        });
        hooks.input_ranges.push(ModInputRange {
            mod_index: 1,
            start: 17,
            count: 1,
        });
        hooks
            .saber_move
            .insert(
                HookKey {
                    priority: 0,
                    mod_index: 0,
                    entry: 0,
                },
                Box::new(WasmSaberMove::new(&h0).expect("saber 0")),
            )
            .expect("insert 0");
        hooks
            .saber_move
            .insert(
                HookKey {
                    priority: 0,
                    mod_index: 1,
                    entry: 0,
                },
                Box::new(WasmSaberMove::new(&h1).expect("saber 1")),
            )
            .expect("insert 1");

        // Only mod 0's bit (bit 16) held -> only mod 0 fires (1500, not 1500*1.5=2000).
        let unlocks = sim::combat::saber::styles::StyleUnlocks::new();
        let site = MoveSite {
            hooks: &hooks.saber_move,
            styles: &[],
            unlocks: &unlocks,
            input_ranges: &hooks.input_ranges,
            components: None,
        };
        let none = site.eval(SimId(1), Some(Style::Medium), 0, Move::A_TL2BR, 0);
        assert_eq!(none, None);

        let only_mod0 = site
            .eval(SimId(1), Some(Style::Medium), 0, Move::A_TL2BR, 1u64 << 16)
            .expect("mod 0 fired");
        assert_eq!(only_mod0.damage_permille, 1250);

        let only_mod1 = site
            .eval(SimId(1), Some(Style::Medium), 0, Move::A_TL2BR, 1u64 << 17)
            .expect("mod 1 fired");
        assert_eq!(only_mod1.damage_permille, 1250);

        // Both bits held -> both mods add +250 -> 1500 permille.
        let both = site
            .eval(
                SimId(1),
                Some(Style::Medium),
                0,
                Move::A_TL2BR,
                (1u64 << 16) | (1u64 << 17),
            )
            .expect("both fired");
        assert_eq!(both.damage_permille, 1500);
        assert_eq!(h0.faults(), 0);
        assert_eq!(h1.faults(), 0);
    }
}

#[cfg(feature = "rig")]
#[test]
fn mod_cast_merges_with_action_bar_and_cross_modifier_precedence() {
    approved_tests::init_stage_plugins();
    use kjk_game::hud_api::{BarUse, merge_bar_use};

    // Finding 4: merging an action bar slot into a BarUse already carrying a
    // mod cast keeps the mod cast's force power AND combines buttons/holds.
    let mut combined = BarUse {
        force: Some(282),
        buttons: sim::buttons::FORCE_POWER,
        holds: 0,
        actions: Vec::new(),
        held: None,
        still: false,
    };
    let slot_used = BarUse {
        force: Some(15),
        buttons: sim::buttons::MEDPAC,
        holds: sim::holds::BLOCK,
        actions: Vec::new(),
        held: Some(0),
        still: true,
    };
    merge_bar_use(&mut combined, slot_used, Some(0), false);
    assert_eq!(combined.force, Some(282));
    assert_eq!(
        combined.buttons,
        sim::buttons::FORCE_POWER | sim::buttons::MEDPAC
    );
    assert_eq!(combined.holds, sim::holds::BLOCK);
    assert_eq!(combined.held, Some(0));
    assert!(combined.still);

    // Finding 7: cross-modifier precedence between base and mod bindings.
    kjk_game::settings::check_cross_modifier_precedence()
        .expect("cross-modifier precedence must pass");
}
