//! The bytes of the hooks' flat values, as a guest reads and writes them.
//!
//! The host writes each value field by field, little-endian, at the field's
//! offset, into bytes that start as zero. A padding byte is therefore
//! always 0, and a guest that reads one reads the same byte on every peer.
//! Copying the struct's memory whole would copy padding bytes whose content
//! Rust does not define.

use std::mem::{offset_of, size_of};

use mod_abi::wasm::{ComponentRowHeader, ComponentStep, StatusStep};
use mod_abi::{
    ActionCtx, AiSeen, AiView, CastCtx, CompHeader, CompWriteHeader, DamageCtx, DamageMod,
    DeliveryKind, EffectCmd, EffectCmds, LastingView, MOST_EFFECT_CMDS, MOST_TACTIC_BIDS,
    MotionCtx, MotionOut, MoveActor, MoveMod, SourceKind, StatDelta, StatusEntry, StatusRequest,
    TacticBid, TacticBids,
};

/// A value the host writes into a guest's memory.
pub(crate) trait Put {
    /// The number of bytes the value takes.
    fn size(&self) -> usize;
    /// Writes the value into `out`, which is `size()` bytes long and all 0.
    fn put(&self, out: &mut [u8]);
}

/// A value the host reads back from a guest's memory.
pub(crate) trait Take: Sized {
    /// The value whose bytes start `bytes`.
    fn take(bytes: &[u8]) -> Self;
}

/// A value a hook fills in. `valid` is false when the guest wrote something
/// the host refuses. `settled` is the value held within the hook's bounds,
/// which the host keeps after a call that succeeded.
pub(crate) trait Output: Put + Take {
    fn valid(&self) -> bool {
        true
    }
    fn settled(self) -> Self {
        self
    }
}

macro_rules! numbers {
    ($($ty:ty),*) => {$(
        impl Put for $ty {
            fn size(&self) -> usize {
                size_of::<$ty>()
            }
            fn put(&self, out: &mut [u8]) {
                out.copy_from_slice(&self.to_le_bytes());
            }
        }
        impl Take for $ty {
            fn take(bytes: &[u8]) -> Self {
                let mut own = [0; size_of::<$ty>()];
                own.copy_from_slice(&bytes[..size_of::<$ty>()]);
                <$ty>::from_le_bytes(own)
            }
        }
    )*};
}

numbers!(u8, i8, u16, i16, u32, i32, u64, f32);

impl Put for SourceKind {
    fn size(&self) -> usize {
        1
    }
    fn put(&self, out: &mut [u8]) {
        out[0] = *self as u8;
    }
}

impl Put for DeliveryKind {
    fn size(&self) -> usize {
        1
    }
    fn put(&self, out: &mut [u8]) {
        out[0] = *self as u8;
    }
}

impl<T: Put> Put for [T] {
    fn size(&self) -> usize {
        self.iter().map(Put::size).sum()
    }
    fn put(&self, out: &mut [u8]) {
        let mut at = 0;
        for item in self {
            let size = item.size();
            item.put(&mut out[at..at + size]);
            at += size;
        }
    }
}

impl<T: Put, const N: usize> Put for [T; N] {
    fn size(&self) -> usize {
        self.as_slice().size()
    }
    fn put(&self, out: &mut [u8]) {
        self.as_slice().put(out);
    }
}

impl<T: Take + Copy + Default, const N: usize> Take for [T; N] {
    fn take(bytes: &[u8]) -> Self {
        let mut out = [T::default(); N];
        let size = size_of::<T>();
        for (at, item) in out.iter_mut().enumerate() {
            *item = T::take(&bytes[at * size..]);
        }
        out
    }
}

impl<T: Put + ?Sized> Put for &T {
    fn size(&self) -> usize {
        (**self).size()
    }
    fn put(&self, out: &mut [u8]) {
        (**self).put(out);
    }
}

/// Two values one after the other. The size of the first is a multiple of
/// the alignment of the second in every pair the hooks use, so the second
/// starts where the guest's `#[repr(C)]` view expects it.
impl<A: Put, B: Put> Put for (A, B) {
    fn size(&self) -> usize {
        self.0.size() + self.1.size()
    }
    fn put(&self, out: &mut [u8]) {
        let (first, second) = out.split_at_mut(self.0.size());
        self.0.put(first);
        self.1.put(second);
    }
}

impl<A: Take, B: Take> Take for (A, B) {
    fn take(bytes: &[u8]) -> Self {
        let first = A::take(bytes);
        (first, B::take(&bytes[size_of::<A>()..]))
    }
}

/// `Put` for a struct, field by field at each field's offset, and `Take`
/// as well for a struct the guest fills in.
macro_rules! flat {
    (put $ty:ident { $($field:ident),* }) => {
        impl Put for $ty {
            fn size(&self) -> usize {
                size_of::<$ty>()
            }
            fn put(&self, out: &mut [u8]) {
                $(
                    let at = offset_of!($ty, $field);
                    let size = self.$field.size();
                    self.$field.put(&mut out[at..at + size]);
                )*
            }
        }
    };
    ($ty:ident { $($field:ident),* }) => {
        flat!(put $ty { $($field),* });
        impl Take for $ty {
            fn take(bytes: &[u8]) -> Self {
                $ty {
                    $($field: Take::take(&bytes[offset_of!($ty, $field)..]),)*
                }
            }
        }
    };
}

flat!(put DamageCtx {
    now_ms,
    attacker,
    target,
    damage,
    spell,
    source,
    delivery,
    damage_type,
    lasting_count,
    comp_count,
    reserved,
    pad
});
flat!(put CompHeader { entity, comp_index, len });
flat!(CompWriteHeader {
    comp_index,
    len,
    op,
    pad
});
flat!(put ComponentStep { now_ms, dt_ms, comp_index, count, stride, reserved, pad });
flat!(ComponentRowHeader { entity, len, flags });
flat!(put CastCtx { now_ms, at, caster, target, caught, row, caught_count });
flat!(put AiSeen {
    id,
    distance_m,
    vitality_permille,
    spell_count,
    spells,
    spells_left_ms,
    statuses,
    foe
});
flat!(put StatusStep { now_ms, dt_ms, count });
flat!(put AiView { now_ms, me, target, seen_count, seen });
flat!(put MoveActor { id, saber_move, stance_set, style, inputs });
flat!(put ActionCtx { now_ms, inputs, actor, target, tag, payload_len, reserved });
flat!(LastingView {
    until,
    by,
    id,
    third,
    spell,
    amount,
    modifies,
    of
});
flat!(StatusRequest {
    duration_ms,
    spell,
    amount,
    modifies,
    of,
    wanted
});
flat!(DamageMod {
    scale_permille,
    status
});
flat!(StatDelta {
    vitality,
    force_points
});
flat!(EffectCmd {
    who,
    amount,
    duration_ms,
    id,
    kind,
    modifies,
    of,
    damage_type
});
flat!(EffectCmds { len, cmds });
flat!(TacticBid {
    score_permille,
    row,
    tag
});
flat!(TacticBids { len, bids });
flat!(MoveMod {
    damage_permille,
    swing_time_permille,
    block_cost_permille
});
flat!(put MotionCtx {
    struct_size,
    comp_offset,
    cc_flags,
    motion_flags,
    now_ms,
    mod_inputs,
    feat_mask,
    origin,
    velocity,
    view,
    ground_normal,
    takeoff_z,
    gravity,
    run_speed,
    dt_ms,
    entity,
    fp,
    max_fp,
    buttons,
    holds,
    grounded,
    forward,
    right,
    up,
    comp_count,
    pad
});
flat!(put MotionOut {
    struct_size,
    writes_offset,
    notices_offset,
    claim_priority,
    pad_hdr,
    accel,
    impulse,
    gravity_permille,
    air_accel_permille,
    max_speed_permille,
    flags,
    legs_anim,
    torso_anim,
    pad
});

impl Take for MotionOut {
    fn take(bytes: &[u8]) -> Self {
        let mut out = MotionOut::default();
        let raw_size = if bytes.len() >= 2 {
            usize::from(u16::take(bytes))
        } else {
            0
        };
        let limit = if raw_size == 0 {
            size_of::<MotionOut>()
        } else {
            raw_size.min(size_of::<MotionOut>())
        }
        .min(bytes.len());
        macro_rules! read_field {
            ($field:ident) => {
                let off = offset_of!(MotionOut, $field);
                let sz = size_of_val(&out.$field);
                if off + sz <= limit {
                    out.$field = Take::take(&bytes[off..]);
                }
            };
        }
        read_field!(struct_size);
        read_field!(writes_offset);
        read_field!(notices_offset);
        read_field!(claim_priority);
        read_field!(pad_hdr);
        read_field!(accel);
        read_field!(impulse);
        read_field!(gravity_permille);
        read_field!(air_accel_permille);
        read_field!(max_speed_permille);
        read_field!(flags);
        read_field!(legs_anim);
        read_field!(torso_anim);
        read_field!(pad);
        out
    }
}

/// The host writes an entry's slot and bearer. `reserved` stays 0 whatever
/// the entry holds.
impl Put for StatusEntry {
    fn size(&self) -> usize {
        size_of::<StatusEntry>()
    }
    fn put(&self, out: &mut [u8]) {
        let slot = offset_of!(StatusEntry, slot);
        self.slot
            .put(&mut out[slot..slot + size_of::<LastingView>()]);
        let bearer = offset_of!(StatusEntry, bearer);
        self.bearer.put(&mut out[bearer..bearer + 4]);
    }
}

impl Output for DamageMod {
    fn settled(self) -> Self {
        self.bounded()
    }
}

impl Output for MoveMod {
    fn settled(self) -> Self {
        self.bounded()
    }
}

impl Output for EffectCmds {
    fn valid(&self) -> bool {
        self.len as usize <= MOST_EFFECT_CMDS
    }
}

impl Output for TacticBids {
    fn valid(&self) -> bool {
        self.len as usize <= MOST_TACTIC_BIDS
    }
    fn settled(self) -> Self {
        self.bounded()
    }
}

impl Output for MotionOut {
    fn settled(self) -> Self {
        self.bounded()
    }
}
