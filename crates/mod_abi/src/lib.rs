//! The flat values that a mod's hooks receive and fill in, and the names
//! and sizes of the WASM mod interface (`docs/SIM.md`, section "Hooks", and
//! `docs/WASM.md`).
//!
//! Every value a hook receives or fills in is a `#[repr(C)]` struct of plain
//! numbers and fixed arrays, or a slice of such structs. None of them refers
//! to an ECS type, a `String` or a `Vec`. The mod host can therefore copy
//! them into a WASM module's memory and back without knowing `sim`. The
//! fields are integers and floats of fixed size, so a struct has the same
//! size and field offsets on `wasm32` as on a 64-bit host. The approved
//! test `phase2a3_mod_abi_layout` pins them.
//!
//! The values a hook fills in hold their kinds as plain integers, not as
//! enums. A hook in another language can write any byte there, and the host
//! reads each one with a function that refuses an unknown number.
//!
//! The crate has no dependencies and builds without `std`, so a WASM mod
//! depends on it and on nothing else of kjk. The hook traits and the hook
//! list are in `sim_core::hooks`, which re-exports everything here.

#![no_std]

pub mod wasm;

/// The ID that stands for "no character" in a hook's value.
pub const NO_ID: u32 = u32::MAX;

/// The damage type that stands for "untyped" in a hook's value.
pub const UNTYPED: u8 = u8::MAX;

/// The largest factor a damage hook may scale a hit's damage by, in
/// thousandths. A factor of 4000 is 4 times the damage.
pub const MOST_SCALE_PERMILLE: u32 = 4000;

/// The most vitality or Force points that the status hooks together may add
/// to or take from one character in one step, in hundredths of a point.
pub const MOST_STAT_DELTA: i32 = 10_000;

/// The most targets a cast names to a power hook. A cast that caught more
/// names only the first ones, in the order the power caught them.
pub const MOST_CAST_TARGETS: usize = 16;

/// The most commands one power hook may give for one cast.
pub const MOST_EFFECT_CMDS: usize = 8;

/// The most characters an enemy tactic hook sees. A chooser that sees more
/// lists only the nearest ones.
pub const MOST_AI_SEEN: usize = 16;

/// The most power rows of running lasting effects that an enemy tactic hook
/// sees on one character. Each row counts once, however many lasting
/// effects it applied. A character with more rows lists only the first
/// ones, in slot order.
pub const MOST_AI_SPELLS: usize = 8;

/// The most bids one enemy tactic hook may make for one choice.
pub const MOST_TACTIC_BIDS: usize = 8;

/// The least factor a lightsaber move hook may set, in thousandths. A
/// factor of 500 is half the base style's number.
pub const LEAST_MOVE_PERMILLE: u32 = 500;

/// The largest factor a lightsaber move hook may set, in thousandths. A
/// factor of 2000 is twice the base style's number.
pub const MOST_MOVE_PERMILLE: u32 = 2000;

/// The highest score a bid may have, in thousandths. The engine's own
/// choices score from 0 to 1000 on the same scale. A higher score is
/// lowered to this one after each hook has run.
pub const MOST_BID_PERMILLE: u32 = 1000;

/// How long before its end a lasting effect of a power may be renewed by a
/// bid, in milliseconds. The engine's own choices never cast a power that
/// only its script casts while a lasting effect of that power runs on the
/// target. A bid may cast it again once every lasting effect of that power
/// on the target ends within this time.
pub const RENEW_WITHIN_MS: u64 = 1000;

/// The bits of `AiSeen::statuses`: the engine's own effects that run on a
/// character. Valor, Energy Resistance, Slow (or Affliction or Plague),
/// a stun, a knock-down, Burst of Speed, Force Armor (Protect) and
/// Force Absorb.
pub mod status {
    pub const VALOR: u16 = 1 << 0;
    pub const RESIST: u16 = 1 << 1;
    pub const SLOWED: u16 = 1 << 2;
    pub const STUNNED: u16 = 1 << 3;
    pub const FLOORED: u16 = 1 << 4;
    pub const SPEED: u16 = 1 << 5;
    pub const PROTECT: u16 = 1 << 6;
    pub const ABSORB: u16 = 1 << 7;
}

/// What dealt a hit.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// A weapon's attack: a blade's, a gun's, fists' or a beast's claws.
    Weapon = 0,
    /// A Force power's hit that the power's own code deals.
    Power = 1,
    /// A script's damage effect.
    Script = 2,
    /// A grenade's blast.
    Blast = 3,
    /// A script's death effect.
    Death = 4,
}

/// What the attacker struck with.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryKind {
    /// No weapon: a power, a script or a blast.
    None = 0,
    Unarmed = 1,
    Baton = 2,
    /// A sword, a vibroblade or a staff.
    Melee = 3,
    Lightsaber = 4,
    Blaster = 5,
}

/// One lasting effect on a character, as a hook sees it. `modifies` is the
/// sim's number for what the effect changes, `spell` the power's row
/// (`u16::MAX` for none), `by` the ID of the character who applied it, and
/// `until` the moment it ends (sim milliseconds).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LastingView {
    pub until: u64,
    pub by: u32,
    pub id: u32,
    pub third: u32,
    pub spell: u16,
    pub amount: i16,
    pub modifies: u8,
    pub of: u8,
}

/// A hit whose damage a damage hook may change. `damage` is the damage
/// after every first-party multiplier, in hundredths of a point.
/// `damage_type` is the damage type's row, or `UNTYPED`. `attacker` is
/// `NO_ID` when nobody dealt the hit.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageCtx {
    pub now_ms: u64,
    pub attacker: u32,
    pub target: u32,
    pub damage: i32,
    pub source: SourceKind,
    pub delivery: DeliveryKind,
    pub damage_type: u8,
}

/// A lasting effect a hook asks to put on a character. It is put on only
/// when `wanted` is 1. It lasts `duration_ms` and carries the power's row
/// `spell`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusRequest {
    pub duration_ms: u32,
    pub spell: u16,
    pub amount: i16,
    pub modifies: u8,
    pub of: u8,
    pub wanted: u8,
}

/// What the damage hooks of one hit change. All hooks of the hit fill in the
/// same value, one after the other. `scale_permille` starts at 1000, which
/// leaves the damage as it is. After each hook the host lowers it to
/// `MOST_SCALE_PERMILLE` if it is higher, so the next hook starts from a
/// factor of at most 4 times. A later hook's status request replaces an
/// earlier hook's.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageMod {
    pub scale_permille: u32,
    pub status: StatusRequest,
}

impl Default for DamageMod {
    #[inline]
    fn default() -> Self {
        DamageMod {
            scale_permille: 1000,
            status: StatusRequest::default(),
        }
    }
}

impl DamageMod {
    /// Multiplies the damage by `percent` percent. A hook that adds 10%
    /// calls it with 110.
    #[inline]
    pub fn scale_percent(&mut self, percent: u32) {
        self.scale_permille = self.scale_permille.saturating_mul(percent) / 100;
    }

    /// Asks for `status` to be put on the target.
    #[inline]
    pub fn request(&mut self, status: StatusRequest) {
        self.status = StatusRequest {
            wanted: 1,
            ..status
        };
    }

    /// The same value with its factor lowered to `MOST_SCALE_PERMILLE` if it
    /// is higher. The host calls it after each hook.
    #[inline]
    pub fn bounded(self) -> DamageMod {
        DamageMod {
            scale_permille: self.scale_permille.min(MOST_SCALE_PERMILLE),
            ..self
        }
    }

    /// `damage` (hundredths) scaled by the factor, held between 0 and
    /// `MOST_SCALE_PERMILLE`.
    #[inline]
    pub fn scaled(&self, damage: i32) -> i32 {
        let scale = i64::from(self.scale_permille.min(MOST_SCALE_PERMILLE));
        i32::try_from(i64::from(damage) * scale / 1000).unwrap_or(i32::MAX)
    }

    /// The status the hooks asked for, if any.
    #[inline]
    pub fn status(&self) -> Option<StatusRequest> {
        (self.status.wanted == 1).then_some(self.status)
    }
}

/// What a status hook adds to the bearer of one lasting effect in one step,
/// in hundredths of a point. The host adds up what every hook wrote for
/// every lasting effect of one bearer. It holds that sum between
/// `-MOST_STAT_DELTA` and `MOST_STAT_DELTA`. It never takes the bearer below
/// 1 vitality point or 0 Force points, and never raises either past the
/// bearer's most at that moment.
///
/// The layout is 8 bytes: `vitality` at byte 0 and `force_points` at byte 4.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatDelta {
    pub vitality: i32,
    pub force_points: i32,
}

impl StatDelta {
    /// The change held within `MOST_STAT_DELTA` each way.
    #[inline]
    pub fn bounded(self) -> StatDelta {
        let within = |points: i32| points.clamp(-MOST_STAT_DELTA, MOST_STAT_DELTA);
        StatDelta {
            vitality: within(self.vitality),
            force_points: within(self.force_points),
        }
    }

    /// The two changes added together, each saturating at the ends of
    /// `i32`.
    #[inline]
    pub fn plus(self, other: StatDelta) -> StatDelta {
        StatDelta {
            vitality: self.vitality.saturating_add(other.vitality),
            force_points: self.force_points.saturating_add(other.force_points),
        }
    }
}

/// One lasting effect running on one character, as a status hook sees it
/// in a step. `bearer` is the ID of the character it runs on, and `slot` is
/// the effect. `reserved` is always 0.
///
/// The host gives a hook every running lasting effect of the step in one
/// slice. The slice lists the characters in the sim's own order, and the
/// effects of each character in the order of its lasting slots. All the
/// entries of one character stand next to each other.
///
/// The layout is 40 bytes with an alignment of 8. `slot` takes bytes 0 to
/// 31: `until` at 0, `by` at 8, `id` at 12, `third` at 16, `spell` at 20,
/// `amount` at 22, `modifies` at 24, `of` at 25, and 6 bytes of padding.
/// `bearer` is at byte 32 and `reserved` at byte 36.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatusEntry {
    pub slot: LastingView,
    pub bearer: u32,
    pub reserved: u32,
}

const _: () = assert!(size_of::<LastingView>() == 32 && align_of::<LastingView>() == 8);
const _: () = assert!(size_of::<StatusEntry>() == 40 && align_of::<StatusEntry>() == 8);
const _: () = assert!(size_of::<StatDelta>() == 8 && align_of::<StatDelta>() == 4);

/// One cast of a Force power, as a power hook sees it. `row` is the power's
/// row. `target` is the character aimed at, or `NO_ID`. The first
/// `caught_count` entries of `caught` are the characters the power caught.
/// `at` is where the power struck (metres).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CastCtx {
    pub now_ms: u64,
    pub at: [f32; 3],
    pub caster: u32,
    pub target: u32,
    pub caught: [u32; MOST_CAST_TARGETS],
    pub row: u16,
    pub caught_count: u16,
}

impl CastCtx {
    /// The characters the power caught.
    #[inline]
    pub fn caught(&self) -> &[u32] {
        &self.caught[..usize::from(self.caught_count).min(MOST_CAST_TARGETS)]
    }

    /// Whether a power hook may name `who`: the caster, the character aimed
    /// at, or one the power caught.
    #[inline]
    pub fn names(&self, who: u32) -> bool {
        who != NO_ID && (who == self.caster || who == self.target || self.caught().contains(&who))
    }
}

/// What a power hook's command does.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmdKind {
    /// Deals `amount` whole points of the damage type `damage_type` to `who`.
    /// The damage type is a row of the game's damage types, 0 to 12, or
    /// `UNTYPED`. The host refuses a command with any other damage type.
    Damage = 1,
    /// Puts a lasting effect on `who`: what it changes (`modifies`), by
    /// `amount`, of `of`, for `duration_ms`. The host refuses a kind of
    /// effect that mods may not use, and a duration of 0 (`sim::hooks`
    /// lists the kinds mods may use and the limits on their amounts).
    AddLasting = 2,
    /// Takes the lasting effect of ID `id` off `who`.
    RemoveLasting = 3,
    /// Throws `who` back and down, away from the caster.
    Push = 4,
}

impl CmdKind {
    /// The kind a command's byte names, or `None` for an unknown byte.
    #[inline]
    pub fn of(byte: u8) -> Option<CmdKind> {
        [
            CmdKind::Damage,
            CmdKind::AddLasting,
            CmdKind::RemoveLasting,
            CmdKind::Push,
        ]
        .into_iter()
        .find(|kind| *kind as u8 == byte)
    }
}

/// One command of a power hook. `kind` is a `CmdKind`'s byte. The other
/// fields mean what that kind says, and the kinds that do not read a field
/// leave it at 0.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EffectCmd {
    pub who: u32,
    pub amount: i32,
    pub duration_ms: u32,
    pub id: u32,
    pub kind: u8,
    pub modifies: u8,
    pub of: u8,
    pub damage_type: u8,
}

impl EffectCmd {
    /// A command of `kind` on `who`.
    #[inline]
    pub fn new(kind: CmdKind, who: u32) -> EffectCmd {
        EffectCmd {
            who,
            kind: kind as u8,
            ..EffectCmd::default()
        }
    }
}

/// The commands a power hook gives for one cast, at most
/// `MOST_EFFECT_CMDS`. The first `len` entries of `cmds` count.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EffectCmds {
    pub len: u32,
    pub cmds: [EffectCmd; MOST_EFFECT_CMDS],
}

impl EffectCmds {
    /// Adds `cmd`. Returns false, and adds nothing, when the list is full.
    #[inline]
    pub fn push(&mut self, cmd: EffectCmd) -> bool {
        let at = self.len as usize;
        if at >= MOST_EFFECT_CMDS {
            return false;
        }
        self.cmds[at] = cmd;
        self.len += 1;
        true
    }

    /// The commands given.
    #[inline]
    pub fn given(&self) -> &[EffectCmd] {
        &self.cmds[..(self.len as usize).min(MOST_EFFECT_CMDS)]
    }
}

/// One character an enemy tactic hook sees. `foe` is 1 for a hostile and 0
/// for an ally or the chooser itself. `distance_m` is how far it stands from
/// the chooser (metres). `vitality_permille` is its vitality as thousandths
/// of its most. The first `spell_count` entries of `spells` are the power
/// rows of the lasting effects running on it, each row once. The same entry
/// of `spells_left_ms` is how long the last of that row's effects still
/// runs, in milliseconds. `statuses` has a bit of `status` set for each of
/// the engine's own effects that runs on it.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AiSeen {
    pub id: u32,
    pub distance_m: f32,
    pub vitality_permille: u16,
    pub spell_count: u16,
    pub spells: [u16; MOST_AI_SPELLS],
    pub spells_left_ms: [u32; MOST_AI_SPELLS],
    pub statuses: u16,
    pub foe: u8,
}

impl AiSeen {
    /// The power rows of the lasting effects running on it.
    #[inline]
    pub fn spells(&self) -> &[u16] {
        &self.spells[..usize::from(self.spell_count).min(MOST_AI_SPELLS)]
    }
}

/// What an enemy tactic hook sees when a character chooses a power. `me` is
/// the chooser's ID and `target` the ID of the character it fights, or
/// `NO_ID`. The first `seen_count` entries of `seen` are the chooser itself
/// and the living foes and allies it sees, nearest first, so the chooser
/// comes first. A foe or an ally counts as seen when it stands within the
/// chooser's sight range, the chooser has a line of sight to it, and the
/// chooser spots it if it is in stealth mode. These are the rules the
/// chooser uses to pick its own foes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AiView {
    pub now_ms: u64,
    pub me: u32,
    pub target: u32,
    pub seen_count: u32,
    pub seen: [AiSeen; MOST_AI_SEEN],
}

impl AiView {
    /// The characters it sees.
    #[inline]
    pub fn seen(&self) -> &[AiSeen] {
        &self.seen[..(self.seen_count as usize).min(MOST_AI_SEEN)]
    }
}

/// One bid of an enemy tactic hook: cast the power of row `row` at the
/// chooser's target, with a score in thousandths. A score above
/// `MOST_BID_PERMILLE` counts as `MOST_BID_PERMILLE`. `tag` is a number the
/// mod picks to tell its own bids apart, and it breaks ties.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TacticBid {
    pub score_permille: u32,
    pub row: u16,
    pub tag: u16,
}

/// The bids one enemy tactic hook makes for one choice, at most
/// `MOST_TACTIC_BIDS`. The first `len` entries of `bids` count.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TacticBids {
    pub len: u32,
    pub bids: [TacticBid; MOST_TACTIC_BIDS],
}

impl TacticBids {
    /// Adds `bid`. Returns false, and adds nothing, when the list is full.
    #[inline]
    pub fn push(&mut self, bid: TacticBid) -> bool {
        let at = self.len as usize;
        if at >= MOST_TACTIC_BIDS {
            return false;
        }
        self.bids[at] = bid;
        self.len += 1;
        true
    }

    /// The bids made.
    #[inline]
    pub fn given(&self) -> &[TacticBid] {
        &self.bids[..(self.len as usize).min(MOST_TACTIC_BIDS)]
    }

    /// The same bids, each score lowered to at most `MOST_BID_PERMILLE`.
    #[inline]
    pub fn bounded(mut self) -> TacticBids {
        for bid in &mut self.bids {
            bid.score_permille = bid.score_permille.min(MOST_BID_PERMILLE);
        }
        self
    }
}

/// The most bytes a mod action's payload may carry (`Action::Mod`, Phase 2B.2).
pub const MAX_MOD_ACTION_PAYLOAD: usize = 64;

/// The bit offset in `Command::extra` where mod `held` inputs begin. Bits
/// `0..MOD_INPUT_BIT_OFFSET` are reserved for first-party inputs.
pub const MOD_INPUT_BIT_OFFSET: u8 = 16;

/// The most `held` inputs all mods in one profile may declare together (bits
/// 16..64 of `Command::extra`).
pub const MOST_MOD_HELD_INPUTS: usize = 48;

/// One lightsaber move of one character, as a move hook sees it. `id` is the
/// character's ID. `style` is its base style's number as Jedi Academy
/// numbers the styles (1 fast, 2 medium, 3 strong, 6 dual, 7 staff), and 0
/// for none. `stance_set` is the number of the stance set it
/// stands in, counted from 1, and 0 for none. `saber_move` is the move's
/// number in the lightsaber move table. `inputs` holds only this hook's
/// mod's `held` input bits from `Command::extra`, shifted down to bit 0.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MoveActor {
    pub id: u32,
    pub saber_move: u16,
    pub stance_set: u8,
    pub style: u8,
    pub inputs: u64,
}

/// One mod action delivered to a mod's `ModAction` hook (`kjk_on_action`,
/// Phase 2B.2). `inputs` holds only this mod's `held` input bits shifted down
/// to bit 0. `actor` is the acting body's ID, `target` is its current target's
/// ID (or `NO_ID`), `tag` is the action tag from `mod.toml`, and `payload_len`
/// is the byte length of the payload following this struct (at most
/// `MAX_MOD_ACTION_PAYLOAD`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActionCtx {
    pub now_ms: u64,
    pub inputs: u64,
    pub actor: u32,
    pub target: u32,
    pub tag: u16,
    pub payload_len: u16,
    pub reserved: u32,
}

/// What the move hooks of one move change, each in thousandths of the base
/// style's number. `damage_permille` scales the damage of the move's blow,
/// `swing_time_permille` the time the swing takes, and `block_cost_permille`
/// the block points a block spends. All hooks of the move fill in the same
/// value, one after the other. Each factor starts at 1000, which leaves the
/// number as it is. The host holds each between `LEAST_MOVE_PERMILLE` and
/// `MOST_MOVE_PERMILLE`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoveMod {
    pub damage_permille: u32,
    pub swing_time_permille: u32,
    pub block_cost_permille: u32,
}

impl Default for MoveMod {
    #[inline]
    fn default() -> Self {
        MoveMod {
            damage_permille: 1000,
            swing_time_permille: 1000,
            block_cost_permille: 1000,
        }
    }
}

impl MoveMod {
    /// Each factor held between `LEAST_MOVE_PERMILLE` and
    /// `MOST_MOVE_PERMILLE`.
    #[inline]
    pub fn bounded(self) -> MoveMod {
        let within = |permille: u32| permille.clamp(LEAST_MOVE_PERMILLE, MOST_MOVE_PERMILLE);
        MoveMod {
            damage_permille: within(self.damage_permille),
            swing_time_permille: within(self.swing_time_permille),
            block_cost_permille: within(self.block_cost_permille),
        }
    }

    /// Multiplies each factor by the matching factor of `other`, in
    /// thousandths.
    #[inline]
    pub fn scale_by(&mut self, other: MoveMod) {
        let times =
            |a: u32, b: u32| (u64::from(a) * u64::from(b) / 1000).min(u64::from(u32::MAX)) as u32;
        self.damage_permille = times(self.damage_permille, other.damage_permille);
        self.swing_time_permille = times(self.swing_time_permille, other.swing_time_permille);
        self.block_cost_permille = times(self.block_cost_permille, other.block_cost_permille);
    }

    /// Whether every factor is 1000, so that the move plays as the base
    /// style's.
    #[inline]
    pub fn is_plain(&self) -> bool {
        *self == MoveMod::default()
    }

    /// `amount` scaled by `permille` thousandths, rounded toward zero.
    #[inline]
    pub fn apply(amount: i64, permille: u32) -> i64 {
        amount.saturating_mul(i64::from(permille)) / 1000
    }
}
