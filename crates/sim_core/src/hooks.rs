//! The hooks a mod adds to the fight, and the flat values they take
//! (`docs/SIM.md`, section "Hooks").
//!
//! Every value a hook receives or fills in is a `#[repr(C)]` struct of plain
//! numbers and fixed arrays, or a slice of such structs. None of them refers
//! to an ECS type, a `String` or a `Vec`. The mod host can therefore copy
//! them into a WASM module's memory and back without knowing `sim`.
//!
//! The values a hook fills in hold their kinds as plain integers, not as
//! enums. A hook in another language can write any byte there, and the host
//! reads each one with a function that refuses an unknown number.
//!
//! Each kind of hook runs from a `HookList`. A list runs its hooks in the
//! order of their `HookKey`: the priority first, lowest first, then the
//! mod's load index, then the entry ID.

/// The ID that stands for "no character" in a hook's value.
pub const NO_ID: u32 = u32::MAX;

/// The damage type that stands for "untyped" in a hook's value.
pub const UNTYPED: u8 = u8::MAX;

/// The largest factor a damage hook may scale a hit's damage by, in
/// thousandths. A factor of 4000 is 4 times the damage.
pub const MOST_SCALE_PERMILLE: u32 = 4000;

/// The most vitality or Force points that one status hook may add or take
/// in one step, in hundredths of a point.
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

/// Where a hook stands in its list. Lists run their hooks in the order of
/// this key, which compares the priority first (lowest first), then the
/// mod's load index (its position in the profile's layers), then the entry
/// ID that the mod gives the hook.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HookKey {
    pub priority: i32,
    pub mod_index: u32,
    pub entry: u32,
}

/// The hooks of one kind, in the order of their keys. `H` is the hook's
/// trait (`dyn DamageHook`, `dyn StatusEffect`, `dyn PowerEffect` or
/// `dyn AiTactic`).
pub struct HookList<H: ?Sized> {
    entries: Vec<(HookKey, Box<H>)>,
}

impl<H: ?Sized> Default for HookList<H> {
    fn default() -> Self {
        HookList::new()
    }
}

impl<H: ?Sized> HookList<H> {
    /// A list with no hooks.
    pub const fn new() -> Self {
        HookList {
            entries: Vec::new(),
        }
    }

    /// Whether the list has no hooks. A hook site asks this first and does
    /// nothing else when it is true.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// How many hooks the list has.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Adds `hook` at the place its `key` names. A key that the list already
    /// has is refused and returned, so that two hooks never tie.
    pub fn insert(&mut self, key: HookKey, hook: Box<H>) -> Result<(), HookKey> {
        match self.entries.binary_search_by(|(own, _)| own.cmp(&key)) {
            Ok(_) => Err(key),
            Err(at) => {
                self.entries.insert(at, (key, hook));
                Ok(())
            }
        }
    }

    /// The keys of the hooks, in the order they run.
    pub fn keys(&self) -> impl Iterator<Item = HookKey> + '_ {
        self.entries.iter().map(|(key, _)| *key)
    }

    /// The hooks, in the order they run.
    pub fn iter(&self) -> impl Iterator<Item = &H> + '_ {
        self.entries.iter().map(|(_, hook)| &**hook)
    }

    /// The hooks with their keys, in the order they run.
    pub fn keyed(&self) -> impl Iterator<Item = (HookKey, &H)> + '_ {
        self.entries.iter().map(|(key, hook)| (*key, &**hook))
    }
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
/// leaves the damage as it is. The host holds it between 0 and
/// `MOST_SCALE_PERMILLE`. A later hook's status request replaces an
/// earlier hook's.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageMod {
    pub scale_permille: u32,
    pub status: StatusRequest,
}

impl Default for DamageMod {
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
    pub fn scale_percent(&mut self, percent: u32) {
        self.scale_permille = self.scale_permille.saturating_mul(percent) / 100;
    }

    /// Asks for `status` to be put on the target.
    pub fn request(&mut self, status: StatusRequest) {
        self.status = StatusRequest {
            wanted: 1,
            ..status
        };
    }

    /// `damage` (hundredths) scaled by the factor, held between 0 and
    /// `MOST_SCALE_PERMILLE`.
    pub fn scaled(&self, damage: i32) -> i32 {
        let scale = i64::from(self.scale_permille.min(MOST_SCALE_PERMILLE));
        i32::try_from(i64::from(damage) * scale / 1000).unwrap_or(i32::MAX)
    }

    /// The status the hooks asked for, if any.
    pub fn status(&self) -> Option<StatusRequest> {
        (self.status.wanted == 1).then_some(self.status)
    }
}

/// What a status hook adds to its bearer in one step, in hundredths of a
/// point. The host holds each between `-MOST_STAT_DELTA` and
/// `MOST_STAT_DELTA`, never takes the bearer below 1 vitality point, and
/// never raises it past its most.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StatDelta {
    pub vitality: i32,
    pub force_points: i32,
}

impl StatDelta {
    /// The change held within `MOST_STAT_DELTA` each way.
    pub fn bounded(self) -> StatDelta {
        let within = |points: i32| points.clamp(-MOST_STAT_DELTA, MOST_STAT_DELTA);
        StatDelta {
            vitality: within(self.vitality),
            force_points: within(self.force_points),
        }
    }
}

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
    pub fn caught(&self) -> &[u32] {
        &self.caught[..usize::from(self.caught_count).min(MOST_CAST_TARGETS)]
    }

    /// Whether a power hook may name `who`: the caster, the character aimed
    /// at, or one the power caught.
    pub fn names(&self, who: u32) -> bool {
        who != NO_ID && (who == self.caster || who == self.target || self.caught().contains(&who))
    }
}

/// What a power hook's command does.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CmdKind {
    /// Deals `amount` whole points of the damage type `damage_type` to `who`.
    Damage = 1,
    /// Puts a lasting effect on `who`: what it changes (`modifies`), by
    /// `amount`, of `of`, for `duration_ms`.
    AddLasting = 2,
    /// Takes the lasting effect of ID `id` off `who`.
    RemoveLasting = 3,
    /// Throws `who` back and down, away from the caster.
    Push = 4,
}

impl CmdKind {
    /// The kind a command's byte names, or `None` for an unknown byte.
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
    pub fn given(&self) -> &[TacticBid] {
        &self.bids[..(self.len as usize).min(MOST_TACTIC_BIDS)]
    }

    /// The same bids, each score lowered to at most `MOST_BID_PERMILLE`.
    pub fn bounded(mut self) -> TacticBids {
        for bid in &mut self.bids {
            bid.score_permille = bid.score_permille.min(MOST_BID_PERMILLE);
        }
        self
    }
}

/// A hook that runs when an enemy chooses a power and bids for the powers
/// it would like the enemy to cast.
pub trait AiTactic: Send + Sync {
    fn score(&self, view: &AiView, out: &mut TacticBids);
}

impl<F: Fn(&AiView, &mut TacticBids) + Send + Sync> AiTactic for F {
    fn score(&self, view: &AiView, out: &mut TacticBids) {
        self(view, out)
    }
}

/// A hook that changes a hit's damage. `target_effects` are the lasting
/// effects running on the target, and it is empty when the target is a
/// door or a placeable.
pub trait DamageHook: Send + Sync {
    fn on_damage(&self, ev: &DamageCtx, target_effects: &[LastingView], acc: &mut DamageMod);
}

impl<F: Fn(&DamageCtx, &[LastingView], &mut DamageMod) + Send + Sync> DamageHook for F {
    fn on_damage(&self, ev: &DamageCtx, target_effects: &[LastingView], acc: &mut DamageMod) {
        self(ev, target_effects, acc)
    }
}

/// A hook that runs each step on each lasting effect running on a
/// character. It may change the slot's `amount`, `of`, `third` and `until`,
/// and add vitality or Force points to its bearer through `out`.
pub trait StatusEffect: Send + Sync {
    fn tick(&self, slot: &mut LastingView, dt_ms: u32, out: &mut StatDelta);
}

impl<F: Fn(&mut LastingView, u32, &mut StatDelta) + Send + Sync> StatusEffect for F {
    fn tick(&self, slot: &mut LastingView, dt_ms: u32, out: &mut StatDelta) {
        self(slot, dt_ms, out)
    }
}

/// A hook that runs after each cast of a Force power and gives commands on
/// the caster and the characters the cast names.
pub trait PowerEffect: Send + Sync {
    fn apply(&self, ctx: &CastCtx, out: &mut EffectCmds);
}

impl<F: Fn(&CastCtx, &mut EffectCmds) + Send + Sync> PowerEffect for F {
    fn apply(&self, ctx: &CastCtx, out: &mut EffectCmds) {
        self(ctx, out)
    }
}
