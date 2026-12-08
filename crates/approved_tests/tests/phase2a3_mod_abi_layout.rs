//! The layout of the hooks' flat values (`mod_abi`, `docs/WASM.md`). A WASM
//! mod reads and writes these structs in its own memory, so their sizes,
//! alignments and field offsets are part of the mod interface. A change to
//! any number here breaks every built mod. The types are `mod_abi`'s, read
//! through their re-export in `sim_core::hooks`. These tests need no game
//! data, and no Wasmtime.

use std::mem::{align_of, offset_of, size_of};

use sim_core::hooks::view::{ViewEntityExt, ViewInputState};
use sim_core::hooks::wasm::{
    ComponentRowHeader, ComponentStep, IO_BYTES, MOST_STATUS_ENTRIES, StatusStep, output_offset,
};
use sim_core::hooks::{
    ActionCtx, AiSeen, AiView, CastCtx, CompHeader, CompWriteHeader, DamageCtx, DamageMod,
    DeliveryKind, EffectCmd, EffectCmds, LastingView, MotionCtx, MotionOut, MoveActor, MoveMod,
    SourceKind, StatDelta, StatusEntry, StatusRequest, TacticBid, TacticBids,
};

/// One value type: its name, its size and alignment in bytes, and the
/// offset of each field, as the type has them and as they are pinned.
struct Layout {
    name: &'static str,
    actual: (usize, usize, Vec<(&'static str, usize)>),
    pinned: (usize, usize, Vec<(&'static str, usize)>),
}

/// A `Layout` row: the type, its pinned size and alignment, and each field
/// with its pinned offset.
macro_rules! layout {
    ($ty:ty, $size:expr, $align:expr, [$($field:ident: $offset:expr),* $(,)?]) => {
        Layout {
            name: stringify!($ty),
            actual: (
                size_of::<$ty>(),
                align_of::<$ty>(),
                vec![$((stringify!($field), offset_of!($ty, $field))),*],
            ),
            pinned: ($size, $align, vec![$((stringify!($field), $offset)),*]),
        }
    };
}

/// Every value type that crosses into a hook has the pinned size,
/// alignment and field offsets. (proposed 2026-12-05, awaiting approval)
#[test]
fn value_types_keep_their_layout() {
    let rows = [
        layout!(SourceKind, 1, 1, []),
        layout!(DeliveryKind, 1, 1, []),
        layout!(LastingView, 32, 8, [
            until: 0, by: 8, id: 12, third: 16, spell: 20, amount: 22, modifies: 24, of: 25,
        ]),
        layout!(DamageCtx, 32, 8, [
            now_ms: 0, attacker: 8, target: 12, damage: 16, spell: 20, source: 22, delivery: 23,
            damage_type: 24, lasting_count: 25, comp_count: 26, reserved: 27, pad: 28,
        ]),
        layout!(CompHeader, 8, 4, [entity: 0, comp_index: 4, len: 6]),
        layout!(CompWriteHeader, 8, 2, [comp_index: 0, len: 2, op: 4, pad: 5]),
        layout!(ComponentStep, 24, 8, [
            now_ms: 0, dt_ms: 8, comp_index: 12, count: 14, stride: 16, reserved: 18, pad: 20,
        ]),
        layout!(ComponentRowHeader, 8, 4, [entity: 0, len: 4, flags: 6]),
        layout!(StatusRequest, 12, 4, [
            duration_ms: 0, spell: 4, amount: 6, modifies: 8, of: 9, wanted: 10,
        ]),
        layout!(DamageMod, 16, 4, [scale_permille: 0, status: 4]),
        layout!(StatDelta, 8, 4, [vitality: 0, force_points: 4]),
        layout!(StatusEntry, 40, 8, [slot: 0, bearer: 32, reserved: 36]),
        layout!(StatusStep, 16, 8, [now_ms: 0, dt_ms: 8, count: 12]),
        layout!(CastCtx, 96, 8, [
            now_ms: 0, at: 8, caster: 20, target: 24, caught: 28, row: 92, caught_count: 94,
        ]),
        layout!(EffectCmd, 20, 4, [
            who: 0, amount: 4, duration_ms: 8, id: 12, kind: 16, modifies: 17, of: 18,
            damage_type: 19,
        ]),
        layout!(EffectCmds, 164, 4, [len: 0, cmds: 4]),
        layout!(AiSeen, 64, 4, [
            id: 0, distance_m: 4, vitality_permille: 8, spell_count: 10, spells: 12,
            spells_left_ms: 28, statuses: 60, foe: 62,
        ]),
        layout!(AiView, 1048, 8, [now_ms: 0, me: 8, target: 12, seen_count: 16, seen: 20]),
        layout!(TacticBid, 8, 4, [score_permille: 0, row: 4, tag: 6]),
        layout!(TacticBids, 68, 4, [len: 0, bids: 4]),
        layout!(MoveActor, 16, 8, [id: 0, saber_move: 4, stance_set: 6, style: 7, inputs: 8]),
        layout!(MoveMod, 12, 4, [
            damage_permille: 0, swing_time_permille: 4, block_cost_permille: 8,
        ]),
        layout!(ActionCtx, 32, 8, [
            now_ms: 0, inputs: 8, actor: 16, target: 20, tag: 24, payload_len: 26, reserved: 28,
        ]),
        layout!(MotionCtx, 120, 8, [
            struct_size: 0, comp_offset: 2, cc_flags: 4, motion_flags: 6, now_ms: 8,
            mod_inputs: 16, feat_mask: 24, origin: 32, velocity: 44, view: 56,
            ground_normal: 68, takeoff_z: 80, gravity: 84, run_speed: 88, dt_ms: 92,
            entity: 96, fp: 100, max_fp: 104, buttons: 108, holds: 110, grounded: 111,
            forward: 112, right: 113, up: 114, comp_count: 115, pad: 116,
        ]),
        layout!(MotionOut, 56, 4, [
            struct_size: 0, writes_offset: 2, notices_offset: 4, claim_priority: 6, pad_hdr: 7,
            accel: 8, impulse: 20, gravity_permille: 32, air_accel_permille: 36,
            max_speed_permille: 40, flags: 44, legs_anim: 48, torso_anim: 50, pad: 52,
        ]),
        layout!(ViewEntityExt, 40, 4, [
            id: 0, aim_pos: 4, velocity: 16, saber_style: 28, saber_lit: 29, grounded: 30,
            pad0: 31, flags_ext: 32, pad1: 36,
        ]),
        layout!(ViewInputState, 64, 8, [
            pressed_mask: 0, held_mask: 8, camera_pos: 16, camera_yaw: 28, camera_pitch: 32,
            camera_fov: 36, mouse_dx: 40, mouse_dy: 44, stick_rx: 48, stick_ry: 52,
            viewport_w: 56, viewport_h: 60,
        ]),
    ];
    for row in rows {
        assert_eq!(row.actual, row.pinned, "the layout of {}", row.name);
    }
}

/// A call of the status hook covers at most 85 entries. Its input, a
/// `StatusStep` of 16 bytes, and its output, 85 entries of 40 bytes and 85
/// deltas of 8 bytes, then fill the I/O buffer of 4,096 bytes exactly. One
/// entry more would not fit. (proposed 2026-12-06, awaiting approval)
#[test]
fn status_calls_fit_the_io_buffer() {
    let call = |entries: usize| {
        output_offset(size_of::<StatusStep>())
            + entries * (size_of::<StatusEntry>() + size_of::<StatDelta>())
    };
    assert_eq!(IO_BYTES, 4096);
    assert_eq!(MOST_STATUS_ENTRIES, 85);
    assert_eq!(call(MOST_STATUS_ENTRIES), 4096);
    assert!(call(MOST_STATUS_ENTRIES + 1) > IO_BYTES);
}
