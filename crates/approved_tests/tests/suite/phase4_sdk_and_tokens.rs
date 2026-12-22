//! Phase 4 PR 4.1 verification: `mod_abi` SDK v0.2 host-testable helpers,
//! `UiTokens::numbers`, `modpad.<mod>.<input>` gamepad key-mapping wiring, and
//! `kjk mod bench` CLI/JSON schema.

use std::collections::BTreeMap;

use mod_abi::view::{
    LookSteerResult, LosResult, ViewCompHeader, ViewEntity, ViewFrameInfo, ViewNoticeHeader,
    WorldMarkerBuilder, WorldMarkerDesc, align4, entity_flags, frame_flags, look_steer_status,
    los_status, marker_flags, marker_style, parse_component_batch, parse_notice_batch,
};
use mod_abi::wasm::{NOTICE_SEAT_BROADCAST, NOTICE_TRAILER_MAGIC, NoticeWriter};
use mod_abi::{
    ActionCtx, DamageCtx, DamageMod, EffectCmds, MotionCtx, MotionOut, NO_ID, TrailerWriter,
    action_call, component_tick_call, damage_call, damage_lasting, motion_call, motion_out_flags,
    move_comp, read_f32_le, read_i16_le, read_u16_le, write_f32_le, write_i16_le, write_u16_le,
};
use ui::intent::Intent;
use ui::screen::Screen;
use ui::screens::key_mapping::KeyEntry;
use ui::tokens::UiTokens;
use ui::vm::{KeyRow, ViewModel};

#[test]
fn sdk_v02_le_and_status_helpers() {
    approved_tests::init_stage_plugins();
    let mut buf = [0u8; 16];
    write_u16_le(&mut buf, 0, 0xBEEF);
    write_i16_le(&mut buf, 2, -1234);
    write_f32_le(&mut buf, 4, 3.25);
    assert_eq!(read_u16_le(&buf, 0), Some(0xBEEF));
    assert_eq!(read_i16_le(&buf, 2), Some(-1234));
    assert_eq!(read_f32_le(&buf, 4), Some(3.25));

    assert_eq!(LosResult::from_raw(los_status::CLEAR), LosResult::Clear);
    assert!(LosResult::Clear.is_clear());
    assert!(!LosResult::Blocked.is_clear());
    assert_eq!(LosResult::from_raw(los_status::BLOCKED), LosResult::Blocked);
    assert_eq!(
        LosResult::from_raw(los_status::BUDGET_EXHAUSTED),
        LosResult::BudgetExhausted
    );
    assert_eq!(LosResult::from_raw(los_status::INVALID), LosResult::Invalid);
    assert_eq!(LosResult::from_raw(-99), LosResult::Invalid);

    assert_eq!(
        LookSteerResult::from_raw(look_steer_status::OK),
        LookSteerResult::Ok
    );
    assert_eq!(
        LookSteerResult::from_raw(look_steer_status::DENIED),
        LookSteerResult::Denied
    );
    assert_eq!(
        LookSteerResult::from_raw(look_steer_status::INVALID),
        LookSteerResult::Invalid
    );
}

#[test]
fn sdk_v02_view_info_entity_and_world_marker_builder() {
    approved_tests::init_stage_plugins();
    let info = ViewFrameInfo {
        view_ms: 42_000,
        dt_secs: 1.0 / 60.0,
        alpha: 0.5,
        own_entity: 7,
        target_entity: NO_ID,
        entity_count: 12,
        flags: frame_flags::PAUSED | frame_flags::LOOK_STEER_ALLOWED,
    };
    assert_eq!(info.own_entity_id(), Some(7));
    assert_eq!(info.target_entity_id(), None);
    assert!(info.is_paused());
    assert!(!info.is_talking());
    assert!(info.is_camera_blocked());
    assert!(!info.is_ui_open());
    assert!(info.look_steer_allowed());

    let ent = ViewEntity {
        id: 9,
        flags: entity_flags::ALIVE | entity_flags::HOSTILE | entity_flags::TARGETABLE,
        pos: [1.0, 2.0, 3.0],
        yaw: 90.0,
        hp: 40,
        max_hp: 100,
        fp: 25,
        max_fp: 50,
        anim_id: 3,
        faction: 2,
        pad0: 0,
        pad1: 0,
    };
    assert!(ent.is_alive());
    assert!(ent.is_hostile());
    assert!(ent.is_targetable());
    assert!(!ent.is_party());
    assert!(!ent.is_fighter());

    let marker: WorldMarkerDesc = WorldMarkerBuilder::new(1, [1.0, 2.0, 3.0])
        .entity(9)
        .color([1.0, 0.2, 0.1, 0.9])
        .size_px(28.0)
        .style(marker_style::RETICLE)
        .depth_sort(true)
        .build();
    assert_eq!(core::mem::size_of::<WorldMarkerDesc>(), 64);
    assert_eq!(marker.id, 1);
    assert_eq!(marker.entity_id, 9);
    assert_eq!(marker.style, marker_style::RETICLE);
    assert_eq!(marker.flags, marker_flags::DEPTH_SORT);
    assert_eq!(marker.reserved, [0; 3]);
}

#[test]
fn sdk_v02_batch_parsers_and_writers() {
    approved_tests::init_stage_plugins();
    // Component batch: 2 entries (5 bytes padded to 8, and 2 bytes padded to 4).
    let mut comp_buf = [0u8; 64];
    let h1 = ViewCompHeader {
        entity_id: 11,
        len: 5,
        pad: 0,
    };
    let h2 = ViewCompHeader {
        entity_id: 22,
        len: 2,
        pad: 0,
    };
    let h1_bytes = unsafe {
        core::slice::from_raw_parts(
            (&h1 as *const ViewCompHeader).cast::<u8>(),
            core::mem::size_of::<ViewCompHeader>(),
        )
    };
    let h2_bytes = unsafe {
        core::slice::from_raw_parts(
            (&h2 as *const ViewCompHeader).cast::<u8>(),
            core::mem::size_of::<ViewCompHeader>(),
        )
    };
    let mut off = 0usize;
    comp_buf[off..off + 8].copy_from_slice(h1_bytes);
    off += 8;
    comp_buf[off..off + 5].copy_from_slice(b"hello");
    off += align4(5);
    comp_buf[off..off + 8].copy_from_slice(h2_bytes);
    off += 8;
    comp_buf[off..off + 2].copy_from_slice(&[0xAA, 0xBB]);
    off += align4(2);

    let mut seen_comps = Vec::new();
    let parsed = parse_component_batch(&comp_buf[..off], 2, |id, bytes| {
        seen_comps.push((id, bytes.to_vec()));
    });
    assert_eq!(parsed, 2);
    assert_eq!(
        seen_comps,
        vec![(11, b"hello".to_vec()), (22, vec![0xAA, 0xBB])]
    );

    // Notice batch: 1 entry (3 bytes padded to 4).
    let mut notice_buf = [0u8; 32];
    let nh = ViewNoticeHeader {
        mod_index: 1,
        tag: 7,
        len: 3,
        pad: 0,
    };
    let nh_bytes = unsafe {
        core::slice::from_raw_parts(
            (&nh as *const ViewNoticeHeader).cast::<u8>(),
            core::mem::size_of::<ViewNoticeHeader>(),
        )
    };
    notice_buf[0..8].copy_from_slice(nh_bytes);
    notice_buf[8..11].copy_from_slice(&[1, 2, 3]);
    let mut seen_notices = Vec::new();
    let n_parsed = parse_notice_batch(&notice_buf[..8 + align4(3)], 1, |m, tag, data| {
        seen_notices.push((m, tag, data.to_vec()));
    });
    assert_eq!(n_parsed, 1);
    assert_eq!(seen_notices, vec![(1, 7, vec![1, 2, 3])]);

    // NoticeWriter auto-commits magic + count on Drop.
    let mut scratch = [0u8; 64];
    {
        let mut nw = NoticeWriter::new(&mut scratch);
        assert!(nw.broadcast(1, &[10, 20]));
        assert!(nw.push(0, 2, &[30]));
        assert_eq!(nw.count(), 2);
    }
    assert_eq!(
        u32::from_le_bytes(scratch[0..4].try_into().unwrap()),
        NOTICE_TRAILER_MAGIC
    );
    assert_eq!(u32::from_le_bytes(scratch[4..8].try_into().unwrap()), 2);

    // TrailerWriter commits both component writes and notices cleanly.
    let mut trailer_buf = [0u8; 512];
    let mut tw = TrailerWriter::new(&mut trailer_buf);
    assert!(tw.set_comp(0, &[1, 2, 3, 4]));
    assert!(tw.remove_comp(1));
    assert_eq!(tw.write_count(), 2);
    let (notices_off, mut nw) = tw.into_notices();
    assert!(notices_off > 4);
    assert!(nw.push(NOTICE_SEAT_BROADCAST, 9, &[0xFF]));
    let notices_bytes = nw.finish();
    assert!(notices_bytes > 8);
    assert_eq!(u32::from_le_bytes(trailer_buf[0..4].try_into().unwrap()), 2);
    assert_eq!(
        u32::from_le_bytes(
            trailer_buf[notices_off..notices_off + 4]
                .try_into()
                .unwrap()
        ),
        NOTICE_TRAILER_MAGIC
    );

    // Zero-write TrailerWriter transitions notices cleanly at offset 0.
    let (empty_off, empty_nw) = TrailerWriter::new(&mut trailer_buf).into_notices();
    assert_eq!(empty_off, 0);
    assert_eq!(empty_nw.finish(), 0);
}

#[test]
fn sdk_v02_sim_call_wrappers() {
    approved_tests::init_stage_plugins();
    // MotionCtx & MotionOut helpers via motion_call.
    let mut m_in = [0u8; 256];
    let mut m_out = [0u8; 256];
    let ctx = MotionCtx {
        mod_inputs: 1u64,
        grounded: 1,
        ..Default::default()
    };
    unsafe {
        m_in.as_mut_ptr().cast::<MotionCtx>().write_unaligned(ctx);
        let mut call = motion_call(
            m_in.as_ptr(),
            m_in.len() as u32,
            m_out.as_mut_ptr(),
            m_out.len() as u32,
        )
        .expect("motion_call");
        assert!(call.ctx().has_input(0));
        assert!(!call.ctx().has_input(1));
        assert!(call.ctx().is_grounded());
        call.out_mut().set_legs_anim(12).set_torso_anim(34);
        assert!(call.write_comp(0, &[1, 2, 3, 4]));
        assert!(call.emit_notice(NOTICE_SEAT_BROADCAST, 3, &[9]));
        assert_eq!(call.finish(), 0);
    }
    let written = unsafe { m_out.as_ptr().cast::<MotionOut>().read_unaligned() };
    assert_eq!(written.legs_anim, 12);
    assert_eq!(written.torso_anim, 34);
    assert_eq!(
        written.flags,
        motion_out_flags::SET_LEGS_ANIM | motion_out_flags::SET_TORSO_ANIM
    );
    assert!(written.notices_offset > written.writes_offset);

    // damage_call round-trips DamageMod + trailer.
    let dmg_in = [0u8; 256];
    let mut dmg_out = [0u8; 512];
    unsafe {
        let mut call = damage_call(
            dmg_in.as_ptr(),
            core::mem::size_of::<DamageCtx>() as u32,
            dmg_out.as_mut_ptr(),
            dmg_out.len() as u32,
        )
        .expect("damage_call");
        call.out_mut().scale_permille = 1250;
        let mut tw = call.finish_with_trailer();
        assert!(tw.set_comp(0, &[7, 8]));
        let (_, mut nw) = tw.into_notices();
        assert!(nw.broadcast(1, &[42]));
        assert!(nw.finish() > 0);
    }
    let dmg_mod = unsafe { dmg_out.as_ptr().cast::<DamageMod>().read_unaligned() };
    assert_eq!(dmg_mod.scale_permille, 1250);

    // action_call round-trips EffectCmds + trailer.
    let act_in = [0u8; 256];
    let mut act_out = [0u8; 512];
    unsafe {
        let mut call = action_call(
            act_in.as_ptr(),
            core::mem::size_of::<ActionCtx>() as u32,
            act_out.as_mut_ptr(),
            act_out.len() as u32,
        )
        .expect("action_call");
        call.out_mut().len = 1;
        let mut tw = call.finish_with_trailer();
        assert!(tw.set_comp(0, &[99]));
    }
    let cmds = unsafe { act_out.as_ptr().cast::<EffectCmds>().read_unaligned() };
    assert_eq!(cmds.len, 1);

    // component_tick_call with 0 rows visits 0 rows and returns clean NoticeWriter.
    let ct_in = [0u8; 64];
    let mut ct_out = [0u8; 128];
    unsafe {
        let mut call = component_tick_call(
            ct_in.as_ptr(),
            ct_in.len() as u32,
            ct_out.as_mut_ptr(),
            ct_out.len() as u32,
        )
        .expect("component_tick_call");
        let mut visited = 0usize;
        call.for_each_row(|_, _, _, _, _| visited += 1);
        assert_eq!(visited, 0);
        assert_eq!(call.notices().finish(), 0);
    }

    let _ = (damage_lasting, move_comp);
}

#[test]
fn ui_tokens_generic_numbers_and_dialog_letterbox() {
    approved_tests::init_stage_plugins();
    let mut tokens = UiTokens::embedded().as_ref().clone();
    assert!((tokens.dialog_letterbox - 1.0).abs() < 1e-6);
    assert!((tokens.number("dialog.letterbox", 0.5) - 1.0).abs() < 1e-6);
    assert!((tokens.number("custom.missing", 42.0) - 42.0).abs() < 1e-6);

    let mut owners = BTreeMap::new();
    let mut diags = Vec::new();
    let mod_a = r#"{
        "dialog": {
            "letterbox": { "$value": 0.25, "$type": "number" }
        },
        "custom": {
            "hudScale": { "$value": 1.5, "$type": "number" }
        }
    }"#;
    tokens
        .apply_override_json("mod-a", mod_a, &mut owners, &mut diags)
        .expect("mod-a numbers override");
    assert!((tokens.dialog_letterbox - 0.25).abs() < 1e-6);
    assert!((tokens.number("custom.hudScale", 0.0) - 1.5).abs() < 1e-6);
    assert!(diags.is_empty());

    // Second mod overriding the same numeric key records a TokenDiagnostic.
    let mod_b = r#"{
        "dialog": {
            "letterbox": { "$value": 0.0, "$type": "number" }
        }
    }"#;
    tokens
        .apply_override_json("mod-b", mod_b, &mut owners, &mut diags)
        .expect("mod-b numbers override");
    assert!((tokens.dialog_letterbox - 0.0).abs() < 1e-6);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].token, "dialog.letterbox");
    assert_eq!(diags[0].earlier_mod, "mod-a");
    assert_eq!(diags[0].winner_mod, "mod-b");
}

#[test]
fn key_entry_handles_modpad_bindings_on_pad_device() {
    approved_tests::init_stage_plugins();
    let mut vm = ViewModel::default();
    vm.pad_keys.push(KeyRow {
        action: "modpad.target-lock-on.lock".to_string(),
        label: "Lock Target".to_string(),
        key: "RightThumb".to_string(),
        movement: false,
        shares: Vec::new(),
        ..Default::default()
    });
    let mut entry = KeyEntry::new("modpad.target-lock-on.lock", &vm);
    let mut intents = Vec::new();
    assert!(entry.raw("Pad:LB+South", &vm, &mut intents));
    assert!(
        intents.contains(&Intent::Setting(
            "modpad.target-lock-on.lock".to_string(),
            "LB+South".to_string()
        )),
        "expected Intent::Setting for modpad binding, got {intents:?}"
    );
}
