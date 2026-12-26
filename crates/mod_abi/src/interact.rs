//! The capability `kjk.interact@1`: moves that two characters do together, unconscious characters,
//! stealth and noise.
//!
//! A mod never changes a character itself. It asks for a change, and the host carries it out after
//! all hooks of the tick or refuses it. A change that happens gives one of the events
//! `actor.held`, `actor.released`, `actor.unconscious`, `actor.woke` and `actor.stealth.changed`.
//! A change that is refused gives the event `change.refused`.

/// The capability that lets a mod hold characters, make them unconscious, hide them and make a
/// noise.
pub const INTERACT_CAPABILITY: &str = "kjk.interact@1";
/// The module that the functions of `kjk.interact@1` are imported from.
pub const INTERACT_MODULE: &str = "kjk_interact_v1";

/// The function that runs in every tick for the characters that have a component which the mod
/// names under `[wasm.actors]` in its `mod.toml`. It runs only on the host, and it does not run at
/// all while no character has such a component.
pub const EXPORT_ACTOR_TICK: &str = "kjk_actor_tick";
/// The most fuel of one call of `kjk_actor_tick`.
pub const ACTOR_FUEL: u64 = 100_000;
/// The most characters of one call of `kjk_actor_tick`. When there are more, it is called again.
pub const MOST_ACTORS_OF_CALL: usize = 64;
/// The most components that a mod can name under `[wasm.actors]`.
pub const MOST_ACTOR_COMPONENTS: usize = 8;

/// `read_actor_hold(who, out) -> 1 when the character is held or unconscious, otherwise 0`
pub const IMPORT_READ_HOLD: &str = "read_actor_hold";
/// `read_actor_state(who, out) -> 1`
pub const IMPORT_READ_STATE: &str = "read_actor_state";
/// `has_noticed(who, other) -> 1 when the first character sees the other one, otherwise 0`
pub const IMPORT_HAS_NOTICED: &str = "has_noticed";
/// `list_near(who, radius_m, out, most) -> how many numbers it wrote`
pub const IMPORT_LIST_NEAR: &str = "list_near";
/// `begin_paired_action(action) -> 0`
pub const IMPORT_BEGIN_PAIRED_ACTION: &str = "begin_paired_action";
/// `cancel_actor_lock(who) -> 0`
pub const IMPORT_CANCEL_LOCK: &str = "cancel_actor_lock";
/// `set_unconscious(who, duration_ms, wakes_on_damage) -> 0`
pub const IMPORT_SET_UNCONSCIOUS: &str = "set_unconscious";
/// `wake_actor(who) -> 0`
pub const IMPORT_WAKE_ACTOR: &str = "wake_actor";
/// `set_stealth(who, enabled, force) -> 0`
pub const IMPORT_SET_STEALTH: &str = "set_stealth";
/// `emit_noise(noise) -> 0`
pub const IMPORT_EMIT_NOISE: &str = "emit_noise";
/// `deal_blow(by, to, damage, silent) -> 0`
pub const IMPORT_DEAL_BLOW: &str = "deal_blow";

/// The farthest that two characters may be from each other when a move of both begins.
pub const MOST_PAIR_METRES: f32 = 3.0;
/// The longest move of two characters, in milliseconds.
pub const MOST_HOLD_MS: u32 = 10_000;
/// The most bytes of the name of an animation.
pub const MOST_ANIMATION_NAME_BYTES: usize = 96;
/// The most characters that `list_near` gives.
pub const MOST_NEAR: usize = 64;
/// The farthest that `list_near` looks for characters.
pub const MOST_NEAR_METRES: f32 = 100.0;
/// The farthest that a noise can be heard.
pub const MOST_NOISE_METRES: f32 = 100.0;

/// What a move does to the characters that it holds, in [`PairedAction::flags`].
pub mod hold_flags {
    /// The characters do not walk.
    pub const LOCK_MOVE: u16 = 1 << 0;
    /// The characters do not turn.
    pub const LOCK_TURN: u16 = 1 << 1;
    /// Nothing hurts the two characters, except the other character of the move and the mod
    /// that holds them.
    pub const INVULNERABLE: u16 = 1 << 2;
    /// The move ends when a third character damages one of the two.
    pub const BREAK_ON_DAMAGE: u16 = 1 << 3;
    /// The move is no attack, so nobody raises an alarm because of it.
    pub const SILENT: u16 = 1 << 4;
    pub const ALL: u16 = LOCK_MOVE | LOCK_TURN | INVULNERABLE | BREAK_ON_DAMAGE | SILENT;
}

/// Where the first character of a move stands and looks, in [`PairedAction::facing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum PairFacing {
    /// Each looks at the other one.
    EachOther = 0,
    /// Both look where the second character looks. The first one stands behind it when the
    /// offset says so.
    SameWay = 1,
    /// Nobody turns.
    AsTheyAre = 2,
}

impl PairFacing {
    pub const WORDS: [&'static str; 3] = ["each_other", "same_way", "as_they_are"];

    pub const fn of_number(number: u8) -> Option<Self> {
        match number {
            0 => Some(Self::EachOther),
            1 => Some(Self::SameWay),
            2 => Some(Self::AsTheyAre),
            _ => None,
        }
    }

    pub fn of_word(word: &str) -> Option<Self> {
        let at = Self::WORDS.iter().position(|of| *of == word)?;
        Self::of_number(at as u8)
    }
}

/// A move that two characters do together, as `begin_paired_action` reads it.
///
/// The names of the two animations are in the memory of the module. A name with no bytes leaves
/// the character in the pose that it has.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct PairedAction {
    /// The character who does the move. The host puts it beside the second one.
    pub actor: u32,
    pub target: u32,
    /// Where the first character stands, in metres from the second one. The first number goes
    /// forward from where the second one looks, the next one to its left, and the last one up.
    pub offset_m: [f32; 3],
    pub duration_ms: u32,
    /// The address and the number of bytes of the name of the first character's animation.
    pub actor_animation: [u32; 2],
    pub target_animation: [u32; 2],
    /// [`hold_flags`].
    pub flags: u16,
    /// A [`PairFacing`].
    pub facing: u8,
    pub reserved: u8,
}

impl PairedAction {
    pub const BYTES: usize = size_of::<Self>();

    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        let words = [
            self.actor,
            self.target,
            self.offset_m[0].to_bits(),
            self.offset_m[1].to_bits(),
            self.offset_m[2].to_bits(),
            self.duration_ms,
            self.actor_animation[0],
            self.actor_animation[1],
            self.target_animation[0],
            self.target_animation[1],
        ];
        for (to, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *to = word.to_le_bytes();
        }
        out[40..42].copy_from_slice(&self.flags.to_le_bytes());
        out[42] = self.facing;
        out
    }

    pub fn from_bytes(bytes: &[u8; Self::BYTES]) -> Self {
        let word = |nth: usize| u32::from_le_bytes([0, 1, 2, 3].map(|at| bytes[nth * 4 + at]));
        Self {
            actor: word(0),
            target: word(1),
            offset_m: [2, 3, 4].map(|nth| f32::from_bits(word(nth))),
            duration_ms: word(5),
            actor_animation: [word(6), word(7)],
            target_animation: [word(8), word(9)],
            flags: u16::from_le_bytes([bytes[40], bytes[41]]),
            facing: bytes[42],
            reserved: 0,
        }
    }
}

/// What holds a character, as `read_actor_hold` writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct HoldRow {
    /// The other character of the move. It is `u32::MAX` when there is none.
    pub partner: u32,
    /// How long the move still goes on, in milliseconds. It is 0 when no move holds the character.
    pub hold_left_ms: u32,
    /// How long the character stays unconscious, in milliseconds. It is 0 when the character is
    /// awake, and `u32::MAX` when it does not wake by itself.
    pub faint_left_ms: u32,
    /// [`hold_flags`].
    pub flags: u16,
    /// 1 when the mod that asks is the one that holds the character.
    pub is_mine: u8,
    pub reserved: u8,
}

impl HoldRow {
    pub const BYTES: usize = size_of::<Self>();

    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        out[..4].copy_from_slice(&self.partner.to_le_bytes());
        out[4..8].copy_from_slice(&self.hold_left_ms.to_le_bytes());
        out[8..12].copy_from_slice(&self.faint_left_ms.to_le_bytes());
        out[12..14].copy_from_slice(&self.flags.to_le_bytes());
        out[14] = self.is_mine;
        out
    }

    pub fn from_bytes(bytes: &[u8; Self::BYTES]) -> Self {
        let word = |nth: usize| u32::from_le_bytes([0, 1, 2, 3].map(|at| bytes[nth * 4 + at]));
        Self {
            partner: word(0),
            hold_left_ms: word(1),
            faint_left_ms: word(2),
            flags: u16::from_le_bytes([bytes[12], bytes[13]]),
            is_mine: bytes[14],
            reserved: 0,
        }
    }
}

/// Where a character is and how it is, as `read_actor_state` writes it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct StateRow {
    /// Where the character stands, in metres from the origin of its area.
    pub at_m: [f32; 3],
    /// Where it looks, in degrees. 0 is the direction of the first axis, and 90 is the direction
    /// of the second one.
    pub yaw_deg: f32,
    /// What is left of its vitality, in whole points. A living character has at least 1.
    pub vitality: i32,
    pub most_vitality: i32,
    /// [`actor_state`].
    pub state: u32,
}

impl StateRow {
    pub const BYTES: usize = size_of::<Self>();

    /// Whether the character is in all of these states.
    pub const fn is(&self, states: u32) -> bool {
        self.state & states == states
    }

    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        let words = [
            self.at_m[0].to_bits(),
            self.at_m[1].to_bits(),
            self.at_m[2].to_bits(),
            self.yaw_deg.to_bits(),
            self.vitality as u32,
            self.most_vitality as u32,
            self.state,
        ];
        for (to, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *to = word.to_le_bytes();
        }
        out
    }
}

/// A noise that characters nearby hear, as `emit_noise` reads it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[repr(C)]
pub struct Noise {
    /// Where the noise is, in metres in the place of `source`.
    pub at_m: [f32; 3],
    /// How far away a character hears it.
    pub radius_m: f32,
    /// The character who makes the noise. Its enemies are the ones who come to look.
    pub source: u32,
}

impl Noise {
    pub const BYTES: usize = size_of::<Self>();

    pub fn to_bytes(self) -> [u8; Self::BYTES] {
        let mut out = [0; Self::BYTES];
        let [x, y, z] = self.at_m.map(f32::to_bits);
        let words = [x, y, z, self.radius_m.to_bits(), self.source];
        for (to, word) in out.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *to = word.to_le_bytes();
        }
        out
    }

    pub fn from_bytes(bytes: &[u8; Self::BYTES]) -> Self {
        let word = |nth: usize| u32::from_le_bytes([0, 1, 2, 3].map(|at| bytes[nth * 4 + at]));
        Self {
            at_m: [0, 1, 2].map(|nth| f32::from_bits(word(nth))),
            radius_m: f32::from_bits(word(3)),
            source: word(4),
        }
    }
}

/// The head of the input of `kjk_actor_tick`. [`Self::rows`] of [`ActorRow`] follow it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct ActorsCtx {
    pub now_ms: u64,
    pub tick: u64,
    pub rows: u32,
    /// How much time went by since the last tick.
    pub dt_ms: u32,
}

/// A character that has a component of the mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(C)]
pub struct ActorRow {
    pub who: u32,
    /// Which component of the mod it has, counted from 0 in the order of `mod.toml`. A character
    /// with two of the components has a row for each of them.
    pub component: u32,
    /// Bits of [`actor_state`].
    pub state: u32,
    pub reserved: u32,
}

/// What a character does while `kjk_actor_tick` runs, in [`ActorRow::state`].
pub mod actor_state {
    pub const ALIVE: u32 = 1 << 0;
    pub const UNCONSCIOUS: u32 = 1 << 1;
    /// A move of two characters holds it.
    pub const HELD: u32 = 1 << 2;
    pub const STEALTH: u32 = 1 << 3;
    pub const IN_COMBAT: u32 = 1 << 4;
    /// The story needs it. Damage does nothing to it, or it always keeps at least 1 point of
    /// vitality.
    pub const PROTECTED: u32 = 1 << 5;
    pub const DROID: u32 = 1 << 6;
    /// An animal or another creature without the skeleton of a human.
    pub const BEAST: u32 = 1 << 7;
}

/// The characters of a call of `kjk_actor_tick`.
pub struct Actors<'a> {
    pub ctx: ActorsCtx,
    pub rows: &'a [ActorRow],
}

/// Reads the arguments of `kjk_actor_tick`.
///
/// # Safety
/// The argument must be the one that the host gave to the hook.
pub unsafe fn actors<'a>(input: *const u8) -> Actors<'a> {
    // SAFETY: the host writes an `ActorsCtx` at `input`, aligned to 8, and then `rows` rows.
    unsafe {
        let ctx = input.cast::<ActorsCtx>().read();
        let rows = input.add(size_of::<ActorsCtx>()).cast::<ActorRow>();
        Actors {
            ctx,
            rows: core::slice::from_raw_parts(rows, ctx.rows as usize),
        }
    }
}

/// The functions of `kjk.interact@1`, for a mod to call. An error is one of the `SIM_ERR_*`
/// numbers.
#[cfg(target_arch = "wasm32")]
pub mod interact {
    use super::{HoldRow, Noise, PairFacing, PairedAction, StateRow};
    use crate::wasm::SIM_ERR_NOT_FOUND;

    #[link(wasm_import_module = "kjk_interact_v1")]
    unsafe extern "C" {
        fn read_actor_hold(who: u32, out: *mut HoldRow) -> i32;
        fn read_actor_state(who: u32, out: *mut StateRow) -> i32;
        #[link_name = "has_noticed"]
        fn ask_noticed(who: u32, other: u32) -> i32;
        fn list_near(who: u32, radius_m: f32, out: *mut u32, most: u32) -> i32;
        fn begin_paired_action(action: *const PairedAction) -> i32;
        fn cancel_actor_lock(who: u32) -> i32;
        #[link_name = "set_unconscious"]
        fn ask_unconscious(who: u32, duration_ms: u32, wakes_on_damage: u32) -> i32;
        fn wake_actor(who: u32) -> i32;
        #[link_name = "set_stealth"]
        fn ask_stealth(who: u32, enabled: u32, force: u32) -> i32;
        #[link_name = "emit_noise"]
        fn ask_noise(noise: *const Noise) -> i32;
        #[link_name = "deal_blow"]
        fn ask_blow(by: u32, to: u32, damage: u32, silent: u32) -> i32;
    }

    fn asked(status: i32) -> Result<(), i32> {
        if status < 0 { Err(status) } else { Ok(()) }
    }

    /// What holds a character. `None` when it is free and awake, or when it is not here.
    pub fn hold_of(who: u32) -> Result<Option<HoldRow>, i32> {
        let mut row = HoldRow::default();
        // SAFETY: the host defines the import with this signature and writes one row.
        match unsafe { read_actor_hold(who, &raw mut row) } {
            0 | SIM_ERR_NOT_FOUND => Ok(None),
            error if error < 0 => Err(error),
            _ => Ok(Some(row)),
        }
    }

    /// Where a character is and how it is. `None` when it is not here.
    pub fn state_of(who: u32) -> Result<Option<StateRow>, i32> {
        let mut row = StateRow::default();
        // SAFETY: the host defines the import with this signature and writes one row.
        match unsafe { read_actor_state(who, &raw mut row) } {
            SIM_ERR_NOT_FOUND => Ok(None),
            error if error < 0 => Err(error),
            _ => Ok(Some(row)),
        }
    }

    /// Whether `who` sees `other` now, by the rules of the game for awareness and stealth.
    pub fn has_noticed(who: u32, other: u32) -> Result<bool, i32> {
        // SAFETY: the host defines the import with this signature.
        match unsafe { ask_noticed(who, other) } {
            error if error < 0 => Err(error),
            answer => Ok(answer != 0),
        }
    }

    /// The characters within `radius_m` metres of `who`, without `who`. The nearest one comes
    /// first. Dead ones are among them.
    pub fn near(who: u32, radius_m: f32, all: &mut [u32]) -> Result<&[u32], i32> {
        // SAFETY: the host defines the import with this signature and writes at most `all.len()`
        // numbers.
        let count = unsafe { list_near(who, radius_m, all.as_mut_ptr(), all.len() as u32) };
        asked(count)?;
        Ok(&all[..count as usize])
    }

    /// A move that two characters do together, for [`begin`].
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Move<'a> {
        pub actor: u32,
        pub target: u32,
        /// Where the first character stands from the second one, in metres: forward from where
        /// the second one looks, to its left, and up. Three zeros leave it where it is.
        pub offset_m: [f32; 3],
        pub facing: PairFacing,
        pub duration_ms: u32,
        /// The names of the two animations. An empty name leaves the character in its pose.
        pub animations: [&'a str; 2],
        /// [`super::hold_flags`].
        pub flags: u16,
    }

    /// Asks that two characters begin a move together.
    pub fn begin(paired: &Move<'_>) -> Result<(), i32> {
        let place = |name: &str| [name.as_ptr() as u32, name.len() as u32];
        let row = PairedAction {
            actor: paired.actor,
            target: paired.target,
            offset_m: paired.offset_m,
            duration_ms: paired.duration_ms,
            actor_animation: place(paired.animations[0]),
            target_animation: place(paired.animations[1]),
            flags: paired.flags,
            facing: paired.facing as u8,
            reserved: 0,
        };
        // SAFETY: the host defines the import with this signature. It reads one row and the two
        // names, which live until the call is over.
        asked(unsafe { begin_paired_action(&raw const row) })
    }

    /// Asks that the mod's own move that holds this character ends for both of its characters.
    pub fn cancel(who: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { cancel_actor_lock(who) })
    }

    /// Asks that a character falls and lies unconscious for this time. With a duration of 0 it
    /// lies there until a mod wakes it, or until damage does.
    pub fn set_unconscious(who: u32, duration_ms: u32, wakes_on_damage: bool) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_unconscious(who, duration_ms, u32::from(wakes_on_damage)) })
    }

    /// Asks that an unconscious character gets up.
    pub fn wake(who: u32) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { wake_actor(who) })
    }

    /// Asks that a character begins to hide or stops. With `force` it can hide without a stealth
    /// unit and in the middle of a fight.
    pub fn set_stealth(who: u32, enabled: bool, force: bool) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_stealth(who, u32::from(enabled), u32::from(force)) })
    }

    /// Asks for a noise that everybody within its radius hears.
    pub fn make_noise(noise: Noise) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature and reads one row.
        asked(unsafe { ask_noise(&raw const noise) })
    }

    /// Asks for a blow that always hits and does exactly this damage. Nobody raises an alarm
    /// because of a silent one.
    pub fn deal_blow(by: u32, to: u32, damage: u32, silent: bool) -> Result<(), i32> {
        // SAFETY: the host defines the import with this signature.
        asked(unsafe { ask_blow(by, to, damage, u32::from(silent)) })
    }
}
