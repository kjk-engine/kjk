//! What changes about a character in a fight: its hit points and second
//! bar (Force or stamina points; hundredths, `docs/COMBAT.md`,
//! C7), whether it lives, its weapon's timer, the timers pain and
//! combat keep, who hurt it last, and a short ring of what happened to it,
//! which render and scripts read.
//! Carried whole in every snapshot.

use crate::combat::ai::Mind;
use crate::combat::effects::Effects;
use crate::combat::force::ForceState;
use crate::combat::gesture::Gesture;
use crate::combat::grab::Grapple;
use crate::combat::idle::{Acting, Rest};
use crate::combat::items::Pack;
use crate::combat::saber::SaberState;
use crate::combat::saber::blades::{Posed, Trail};
use crate::combat::saber::grace::{self, Grace};
use crate::combat::saber::sweep::Swing;
use crate::combat::sheet::{Delivery, Sheet, flags};
use crate::combat::specials::Shooting;
use crate::input::Command;
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

/// Whether a character acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Life {
    Alive,
    /// Its death animation plays; it takes no commands.
    Dead,
    /// A party member at 0 HP (I30 P11): it lies as the dead do and takes
    /// no commands, until the fight ends or a player revives it
    /// (`Fighter::fallen`).
    Downed,
}

/// A downed party member's fall: when, and who is reviving it (I30 P11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fallen {
    /// Sim ms it went down.
    pub since_ms: u64,
    pub revive: Option<Revive>,
}

/// A player holding use on a downed party member (`world::falls`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Revive {
    pub by: SimId,
    /// Sim ms the hold began, and how long it must last (ms).
    pub from_ms: u64,
    pub needs_ms: u32,
}

impl Revive {
    const BLANK: Revive = Revive {
        by: SimId(0),
        from_ms: 0,
        needs_ms: 0,
    };

    /// How far along it is at `now_ms`, 0 to 1: what views show.
    pub fn done(&self, now_ms: u64) -> f32 {
        let held = now_ms.saturating_sub(self.from_ms) as f32;
        (held / self.needs_ms.max(1) as f32).min(1.0)
    }

    fn encode(&self, out: &mut Writer) {
        out.u32(self.by.0);
        out.u64(self.from_ms);
        out.u32(self.needs_ms);
    }

    fn decode(input: &mut Reader) -> Result<Revive, DecodeError> {
        Ok(Revive {
            by: SimId(input.u32()?),
            from_ms: input.u64()?,
            needs_ms: input.u32()?,
        })
    }
}

impl Fallen {
    const BLANK: Fallen = Fallen {
        since_ms: 0,
        revive: None,
    };

    fn encode(&self, out: &mut Writer) {
        out.u64(self.since_ms);
        write_fixed(out, self.revive.as_ref(), &Revive::BLANK, Revive::encode);
    }

    fn decode(input: &mut Reader) -> Result<Fallen, DecodeError> {
        Ok(Fallen {
            since_ms: input.u64()?,
            revive: read_fixed(input, &Revive::BLANK, Revive::decode, "revive flag")?,
        })
    }
}

/// Where a hit landed (JA's hit locations; I23 3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Location {
    None = 0,
    Head,
    Chest,
    ChestLeft,
    ChestRight,
    Back,
    BackLeft,
    BackRight,
    Waist,
    ArmLeft,
    ArmRight,
    HandLeft,
    HandRight,
    LegLeft,
    LegRight,
    FootLeft,
    FootRight,
}

impl Location {
    /// Every location, in index order.
    pub const ALL: [Location; 17] = [
        Location::None,
        Location::Head,
        Location::Chest,
        Location::ChestLeft,
        Location::ChestRight,
        Location::Back,
        Location::BackLeft,
        Location::BackRight,
        Location::Waist,
        Location::ArmLeft,
        Location::ArmRight,
        Location::HandLeft,
        Location::HandRight,
        Location::LegLeft,
        Location::LegRight,
        Location::FootLeft,
        Location::FootRight,
    ];

    /// JA's damage multiplier for the location, in thousandths
    /// (`rules::combat::location`).
    pub fn per_mille(self) -> i64 {
        self.per_mille_with_rules(&rules::DEFAULTS)
    }

    /// [`Self::per_mille`] reading a live [`rules::RuleBook`].
    pub fn per_mille_with_rules(self, book: &rules::RuleBook) -> i64 {
        let location = &book.combat.location;
        match self {
            Location::Head => location.head,
            Location::ArmLeft | Location::ArmRight => location.arm,
            Location::LegLeft | Location::LegRight => location.leg,
            Location::HandLeft | Location::HandRight => location.hand,
            Location::FootLeft | Location::FootRight => location.foot,
            _ => location.body,
        }
    }

    fn from_index(index: u8) -> Option<Location> {
        Location::ALL.get(usize::from(index)).copied()
    }
}

/// How a hit ended (KOTOR's attack results, as `GetLastAttackResult`
/// reads them; I22 section 8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Hit = 1,
    Critical = 2,
    /// `EffectAssuredHit`.
    Automatic = 3,
    /// Blocked by a saber.
    Parried = 4,
    /// A bolt deflected or reflected.
    Deflected = 5,
    /// It could not harm the target (friendly fire off, plot, neutral).
    Refused = 6,
    /// A script's visual effect on it (`Event::visual`): nothing struck.
    Visual = 7,
    /// The attack roll did not beat the target's defence: nothing struck
    /// (a `[sim]` mod's pre-resolved blow, PR 5.1).
    Miss = 8,
    /// The target dodged or evaded the blow: nothing struck (a `[sim]`
    /// mod's pre-resolved blow, PR 5.1).
    Dodged = 9,
}

/// A script's visual effect (`EffectVisualEffect`, `EffectBeam`): its
/// `visualeffects.2da` row, how long it lasts (ms; 0 once), and for a beam
/// the body part it reaches from its source (`Event::by`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Visual {
    pub row: u16,
    pub ms: u32,
    pub beam: bool,
    pub part: u8,
}

impl Visual {
    const BLANK: Visual = Visual {
        row: 0,
        ms: 0,
        beam: false,
        part: 0,
    };

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u16(self.row);
        out.u32(self.ms);
        out.u8(u8::from(self.beam));
        out.u8(self.part);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Visual, DecodeError> {
        Ok(Visual {
            row: input.u16()?,
            ms: input.u32()?,
            beam: input.u8()? != 0,
            part: input.u8()?,
        })
    }
}

impl Outcome {
    /// Whether the blow struck the target: a hit, a critical hit or an
    /// automatic hit. A parried, deflected, refused, missed or dodged blow,
    /// and a visual effect, strike nothing.
    pub fn lands(self) -> bool {
        matches!(self, Outcome::Hit | Outcome::Critical | Outcome::Automatic)
    }

    fn from_index(index: u8) -> Option<Outcome> {
        Some(match index {
            1 => Outcome::Hit,
            2 => Outcome::Critical,
            3 => Outcome::Automatic,
            4 => Outcome::Parried,
            5 => Outcome::Deflected,
            6 => Outcome::Refused,
            7 => Outcome::Visual,
            8 => Outcome::Miss,
            9 => Outcome::Dodged,
            _ => return None,
        })
    }
}

/// One thing that happened to a character, for render (sparks, flinches,
/// numbers) and scripts (`GetLastDamager`, `GetTotalDamageDealt`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    /// Counts up by one per event (wrapping): a view sees which it drew.
    pub sequence: u16,
    pub tick: u64,
    /// Who did it; `None` for the world or a script.
    pub by: Option<SimId>,
    pub result: Outcome,
    pub location: Location,
    /// Hundredths of an HP taken.
    pub damage: i32,
    /// What struck: a weapon's delivery (a bolt's blaster, a blade's, a
    /// fist's), also what was turned (a parried blade, a deflected bolt);
    /// none for a power, a blast or a script. What a view plays (a
    /// blaster's impact, a blade's sparks, a block's flare).
    pub weapon: Option<Delivery>,
    /// Where a block happened, in whole units: where the blades met, or
    /// the bolt was turned (what a view plays its flare at); none for hits.
    /// A visual effect's place, if it was put at one.
    pub at: Option<[i32; 3]>,
    /// A script's visual effect (`Outcome::Visual`).
    pub visual: Option<Visual>,
    /// A bolt that met a blade which was not blocking it and was turned
    /// wildly (`Outcome::Deflected`). The holder did not choose this block,
    /// so `defence::bolts_turned_lately` does not count it.
    pub wild: bool,
}

/// How many events a fighter keeps: enough for a shotgun's shards and a
/// crit in one step.
pub const EVENTS: usize = 8;

impl Event {
    /// Hit points shown by the combat log and floating numbers. A death
    /// effect records a sentinel instead of a measured amount.
    pub fn whole_damage(&self) -> Option<i32> {
        (self.damage != super::damage::DEATH_BLOW)
            .then(|| ((i64::from(self.damage) + 50) / 100) as i32)
    }

    /// What an empty slot holds on the wire.
    const BLANK: Event = Event {
        sequence: 0,
        tick: 0,
        by: None,
        result: Outcome::Hit,
        location: Location::None,
        damage: 0,
        weapon: None,
        at: None,
        visual: None,
        wild: false,
    };

    /// `point` (units) as an event keeps it.
    pub fn units(point: [f32; 3]) -> [i32; 3] {
        point.map(|v| v.round() as i32)
    }

    /// A visual effect shown at step `tick`, by `by`, at `at` (units) if
    /// put at a place (`Outcome::Visual`).
    pub fn visual(visual: Visual, by: Option<SimId>, at: Option<[i32; 3]>, tick: u64) -> Event {
        Event {
            tick,
            by,
            result: Outcome::Visual,
            at,
            visual: Some(visual),
            ..Event::BLANK
        }
    }

    /// Where it happened (units), if it says.
    pub fn point(&self) -> Option<[f32; 3]> {
        self.at.map(|at| at.map(|v| v as f32))
    }

    fn encode(&self, out: &mut Writer) {
        out.u16(self.sequence);
        out.u64(self.tick);
        write_fixed(out, self.by.as_ref(), &SimId(0), encode_id);
        out.u8(self.result as u8);
        out.u8(self.location as u8);
        out.u32(self.damage as u32);
        write_fixed(out, self.weapon.as_ref(), &Delivery::Unarmed, |d, out| {
            out.u8(d.index())
        });
        write_fixed(out, self.at.as_ref(), &[0; 3], |at, out| {
            for v in at {
                out.u32(*v as u32);
            }
        });
        write_fixed(out, self.visual.as_ref(), &Visual::BLANK, Visual::encode);
        out.u8(u8::from(self.wild));
    }

    fn decode(input: &mut Reader) -> Result<Event, DecodeError> {
        let sequence = input.u16()?;
        let tick = input.u64()?;
        let by = read_fixed(input, &SimId(0), decode_id, "event source flag")?;
        let at = input.at();
        let result = Outcome::from_index(input.u8()?).ok_or(input.invalid("event result", at))?;
        let at = input.at();
        let location =
            Location::from_index(input.u8()?).ok_or(input.invalid("event location", at))?;
        let damage = input.u32()? as i32;
        let weapon = read_fixed(
            input,
            &Delivery::Unarmed,
            decode_delivery,
            "event weapon flag",
        )?;
        let point = read_fixed(
            input,
            &[0; 3],
            |input| {
                Ok([
                    input.u32()? as i32,
                    input.u32()? as i32,
                    input.u32()? as i32,
                ])
            },
            "event point flag",
        )?;
        let visual = read_fixed(input, &Visual::BLANK, Visual::decode, "event visual flag")?;
        let mut wild = false;
        if input.since(crate::since::snapshot::FEAT_BLASTERS_AGAINST_JEDI) {
            let at = input.at();
            let flag = input.u8()?;
            if flag > 1 {
                return Err(input.invalid("event wild flag", at));
            }
            wild = flag == 1;
        }
        Ok(Event {
            sequence,
            tick,
            by,
            result,
            location,
            damage,
            weapon,
            at: point,
            visual,
            wild,
        })
    }
}

fn decode_delivery(input: &mut Reader) -> Result<Delivery, DecodeError> {
    let at = input.at();
    Delivery::from_index(input.u8()?).ok_or(input.invalid("event weapon", at))
}

/// The attack button as bare hands read it (`world::strikes`): whether it
/// was held on the step before, and whether it was pressed during a punch,
/// so the next punch follows it. Also the chain the punches make: how many
/// plain punches it has thrown since its last finisher (`count`), which of
/// its style's finishers the punch under way is (`finisher`, 1 to
/// `FINISHERS`, 0 for a plain punch, `rules::duel::fists`), and the style it
/// is thrown in (`style`, `Melee::fist_style`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Fists {
    pub held: bool,
    pub queued: bool,
    pub finisher: u8,
    pub style: u8,
    pub count: u8,
}

impl Fists {
    /// The styles a punch is thrown in (`Melee::fist_style`).
    pub const STYLES: u8 = 3;
    /// The finishers each style throws (two bits).
    pub const FINISHERS: u8 = 3;
    /// The most plain punches a chain counts (two bits).
    const COUNTS: u8 = 4;

    /// Whether the punch under way is a finisher.
    pub fn finishing(self) -> bool {
        self.finisher > 0
    }

    fn code(self) -> u8 {
        let flags = u8::from(self.held) | u8::from(self.queued) << 1;
        flags | self.style << 2 | self.count << 4 | self.finisher << 6
    }

    fn decode(code: u8) -> Option<Fists> {
        let style = (code >> 2) & 0b11;
        let count = (code >> 4) & 0b11;
        let finisher = code >> 6;
        (style < Self::STYLES && count < Self::COUNTS && finisher <= Self::FINISHERS).then_some(
            Fists {
                held: code & 1 != 0,
                queued: code & 2 != 0,
                finisher,
                style,
                count,
            },
        )
    }
}

/// See the module documentation. Its encoding has one width whatever it
/// holds (absent values are written blank behind their flag), so a
/// snapshot's bytes stay in place from one tick to the next and the
/// network's XOR deltas of them stay small (`net::codec`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fighter {
    /// Hundredths of an HP; the sheet has the maximum.
    pub hp: i32,
    /// Hundredths of a point of the second bar (`Sheet::pool`): FP for a
    /// Force user, stamina for anyone else.
    pub fp: i32,
    pub life: Life,
    /// Milliseconds before the weapon may act again (`weaponTime`).
    pub weapon_wait_ms: i32,
    /// Which hand's weapon is out: 0 right, 1 left (or a second saber).
    pub hand: u8,
    /// Sim ms until which it counts as in combat (`COMBAT_MS` after the last
    /// hit or attack, reone's rule).
    pub combat_until: u64,
    /// Sim ms until which a pain animation plays: a creature does nothing
    /// new meanwhile (JA's pain debounce).
    pub pain_until: u64,
    /// When (sim ms) its last punch with bare hands began, 0 for never: the
    /// spin kick's combo reads it (`motion::Move::spin_combo`).
    pub punched_at: u64,
    /// Its attack button as the punches with bare hands under the Advanced
    /// rules read it (`world::strikes`): held on the step before, and a
    /// press made during a punch, kept for the next.
    pub fists: Fists,
    /// The finisher (1 to 3) the movement keys picked as its grab began,
    /// 0 for no key (`world::grapples`).
    pub grab_pick: u8,
    /// When (sim ms) its last stun baton swing began, 0 for never: only a
    /// swing's own time lands a baton blow (`world::strikes`), not the
    /// weapon timer a grenade's throw or a weapon change raises.
    pub swung_at: u64,
    /// The last to hurt it, and when (sim ms).
    pub last_attacker: Option<(SimId, u64)>,
    /// The grab it is in, holding or held, while a grapple finisher plays
    /// (`world::grapples`).
    pub grapple: Option<Grapple>,
    /// The grabber whose finishing hit kills this fighter on the first
    /// running `HitHurt` stage (`world::grapples::finish`, `modes::transition`
    /// step 3, `world::harm::hurt`). Carried in snapshots so a pause,
    /// resync, late join, or rollback never drops the finishing hit.
    pub finisher: Option<SimId>,
    /// When (sim ms) a script's push last threw it (`EffectForcePushed`,
    /// `EffectForcePushTargeted`: a blast), 0 for never: the view throws
    /// it as a ragdoll from then (`cast::blasted`).
    pub blasted_ms: u64,
    /// The stance set it stands, walks and holds a block in under MDA, 0
    /// for none (`skeleton::stance`).
    pub stance_set: u8,
    /// The stance set it was given that it takes up when its swing allows,
    /// if any.
    pub stance_queued: Option<u8>,
    /// A faction set at run time (`ChangeToStandardFaction`), else the
    /// sheet's.
    pub faction: Option<u8>,
    /// Who it is fighting (`GetAttackTarget`); a creature's mind keeps it.
    pub target: Option<SimId>,
    /// The last command it acted on: what prediction repeats for a
    /// character whose mind runs on the authority only.
    pub last_command: Command,
    /// A ring: event `n` in slot `n % EVENTS`; a view compares sequence
    /// numbers to see which it has not drawn.
    pub events: [Option<Event>; EVENTS],
    /// The next event's sequence number.
    pub next_event: u16,
    /// Its saber or melee weapon (`combat::saber`).
    pub saber: SaberState,
    /// Its Force (`combat::force`).
    pub force: ForceState,
    /// A creature's mind (`combat::ai`); a player's stays idle.
    pub mind: Mind,
    /// Its blaster's feat special under way, and the penalties of the last
    /// (`combat::specials`).
    pub shooting: Shooting,
    /// What it used of what it carries, and what still runs on it
    /// (`combat::items`: a throw's charge, a heal, a shield, a stim, and
    /// poison and weakness from grenades).
    pub pack: Pack,
    /// What the server's copy of its skeleton plays, where its blades were
    /// last tick, and what its attack under way owes (I24,
    /// `combat::saber::blades`, `sweep`).
    pub pose: Posed,
    pub trails: [Option<Trail>; 2],
    pub swing: Swing,
    /// KOTOR's effects on it (`combat::effects`: valor, energy
    /// resistance, Slow's chain).
    pub effects: Effects,
    /// Blade hits held for it while its late view catches up (I25, C19,
    /// `combat::saber::grace`): a remote player's only.
    pub grace: Grace,
    /// Standing at rest, toward an idle animation (`combat::idle`).
    pub rest: Rest,
    /// What a script has it play (`combat::idle::Acting`).
    pub acting: Option<Acting>,
    /// The conversation line's gesture it plays in `acting`, and what it
    /// goes back to when the gesture ends (`combat::gesture`).
    pub gesture: Option<Gesture>,
    /// Down, if it is (`Life::Downed`, I30 P11): since when, and who
    /// revives it.
    pub fallen: Option<Fallen>,
    /// Stealth and the skill buttons (`Covert`).
    pub covert: Covert,
    /// Who says whether its weapon is out (`Sheath`).
    pub sheath: Sheath,
    /// TSL's fake combat (the executable's combat reason 2): sim ms until
    /// which it stands in combat without a fight, weapon out, no combat
    /// round (`HELD`: until a script ends it, `SetFakeCombatState`; 8 s
    /// after a flourish, `CreatureFlourishWeapon`). A real fight ends it.
    pub fake_until: u64,
    /// When its weapon may flourish again (sim ms; the executable's 1 s).
    pub flourish_ready: u64,
    /// What scripts made of its body for good (`Look`).
    pub look: Look,
    /// A script's `EnableRendering(oObject, FALSE)` hid it: it is not drawn
    /// and nobody targets it. The flag belongs to the creature in its area,
    /// as in both games. A creature carried into another module, or made
    /// again from the party table, is drawn.
    pub hidden: bool,
    /// Whether Bao-Dur's Shield Breaker is armed for his next melee or unarmed
    /// strike, collapsing the target's active energy shield on hit.
    pub shield_breaker: bool,
    /// Unarmed kick/grab state shared across both Jedi Academy and Advanced
    /// rules (kept off `Duel` so JA rules never touch duel state).
    pub unarmed: Unarmed,
    /// The main character's level at the moment this creature spawned when
    /// scaled by KOTOR 2's `autobalance.2da` (`PCLevelAtSpawn`), used for
    /// enemy weapon damage scaling and kill XP (`0` when unscaled or loaded
    /// from an older snapshot).
    pub spawn_player_level: u8,
}

/// Unarmed kick and grab state carried on `Fighter` so both Jedi Academy and
/// Advanced rules can track kick presses, repeat guards, and kick charges
/// without touching `Duel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Unarmed {
    /// Whether the kick input was held on the previous step.
    pub kick_held: bool,
    /// Direction remembered during a bare-handed kick charge (`0` F, `1` B, `2` L, `3` R).
    pub kick_dir: u8,
    /// Sim ms until which a kick does not knock this fighter down.
    pub kick_guard_until: u64,
    /// Sim ms until which a quick kick does not stagger this fighter.
    pub stagger_guard_until: u64,
    /// Sim ms until which this fighter cannot be grabbed again.
    pub grab_guard_until: u64,
    /// How long (ms) the current kick wind-up has been held.
    pub kick_charge_ms: u16,
    /// The charge (ms) of the kick currently playing (`0` for a quick tap).
    pub kick_power_ms: u16,
}

impl Unarmed {
    fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(self.kick_held) | ((self.kick_dir & 0b11) << 1));
        out.u64(self.kick_guard_until);
        out.u64(self.stagger_guard_until);
        out.u64(self.grab_guard_until);
        out.u16(self.kick_charge_ms);
        out.u16(self.kick_power_ms);
    }

    fn decode(input: &mut Reader) -> Result<Unarmed, DecodeError> {
        let at = input.at();
        let flags = input.u8()?;
        if flags > 0b111 {
            return Err(input.invalid("unarmed flags", at));
        }
        Ok(Unarmed {
            kick_held: flags & 1 != 0,
            kick_dir: (flags >> 1) & 0b11,
            kick_guard_until: input.u64()?,
            stagger_guard_until: input.u64()?,
            grab_guard_until: input.u64()?,
            kick_charge_ms: input.u16()?,
            kick_power_ms: input.u16()?,
        })
    }
}

/// What scripts made of a body for good (I35): TSL's `ChangeObjectAppearance`
/// puts an `appearance.2da` row in place of its template's (its stats'
/// appearance, kept with it); `DuplicateHeadAppearance` gives it another
/// creature's head (a `heads.2da` row, kept as KOTOR keeps it, a byte).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Look {
    pub appearance: Option<u16>,
    pub head: Option<u8>,
}

impl Look {
    pub(crate) fn encode(&self, out: &mut Writer) {
        write_fixed(out, self.appearance.as_ref(), &0, |row, out| out.u16(*row));
        write_fixed(out, self.head.as_ref(), &0, |row, out| out.u8(*row));
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Look, DecodeError> {
        Ok(Look {
            appearance: read_fixed(input, &0, |input| input.u16(), "appearance flag")?,
            head: read_fixed(input, &0, |input| input.u8(), "head flag")?,
        })
    }
}

/// `Fighter::fake_until` held until a script lets go.
pub const HELD: u64 = u64::MAX;

/// Who says whether a fighter's weapon is out: KOTOR's own rule, its
/// player, or a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sheath {
    /// The game: out in a fight, put away `COMBAT_MS` after it, as
    /// KOTOR shows weapons only in a fight.
    #[default]
    Fight,
    /// Its player put it away (the holster key, `Action::Holster`): away
    /// even in a fight, until it attacks or changes weapons.
    Holstered,
    /// A script holds its lightsaber lit (`SetLightsaberPowered` with its
    /// override) until it lets go.
    Lit,
    /// Its player asked to put it away (the holster key), its weapon step
    /// not yet done with it (a swing finishing): the put-away plays (a
    /// blade's flourish, a gun lowered), then `Holstered`.
    Holstering,
    /// Its player drew it (the draw or holster key, `Action::Holster`). The
    /// 8 s rule does not put it away. It ends when the key is pressed again,
    /// when a conversation begins, in the player restrict mode, and when no
    /// player controls its body any more.
    Drawn,
}

impl Sheath {
    fn code(self) -> u8 {
        self as u8
    }

    fn decode(input: &mut Reader) -> Result<Sheath, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => Sheath::Fight,
            1 => Sheath::Holstered,
            2 => Sheath::Lit,
            3 => Sheath::Holstering,
            4 => Sheath::Drawn,
            _ => return Err(input.invalid("sheath", at)),
        })
    }
}

/// Stealth and the skill buttons: whether in stealth mode, the skill
/// buttons held on the last step (a use on a press), and until when an
/// attack that ended stealth still lands as its opener (sim ms,
/// `stealth::OPENER_MS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Covert {
    pub stealth: bool,
    pub held: u16,
    pub opener_until: u64,
}

impl Covert {
    /// An attack leaves at `now` (sim ms): a shot leaves the gun, or a
    /// grenade leaves the hand. In Stealth Mode this opens the Sneak Attack
    /// Window (`stealth::OPENER_MS`). Stealth Mode itself ends later in the
    /// same step, in `world::covert`, which also tells the player.
    pub fn attacked(&mut self, now: u64) {
        if self.stealth {
            self.opener_until = now + crate::stealth::OPENER_MS;
        }
    }

    fn encode(&self, out: &mut Writer) {
        out.u8(u8::from(self.stealth));
        out.u16(self.held);
        out.u64(self.opener_until);
    }

    fn decode(input: &mut Reader) -> Result<Covert, DecodeError> {
        let at = input.at();
        let stealth = match input.u8()? {
            0 => false,
            1 => true,
            _ => return Err(input.invalid("stealth", at)),
        };
        Ok(Covert {
            stealth,
            held: input.u16()?,
            opener_until: input.u64()?,
        })
    }
}

impl Fighter {
    /// At full health with `max_hp` and `max_fp` (whole points).
    pub fn fresh(max_hp: u16, max_fp: u16) -> Fighter {
        Fighter {
            hp: i32::from(max_hp) * 100,
            fp: i32::from(max_fp) * 100,
            life: Life::Alive,
            weapon_wait_ms: 0,
            hand: 0,
            combat_until: 0,
            pain_until: 0,
            punched_at: 0,
            fists: Fists::default(),
            grab_pick: 0,
            swung_at: 0,
            last_attacker: None,
            grapple: None,
            finisher: None,
            blasted_ms: 0,
            stance_set: 0,
            stance_queued: None,
            faction: None,
            target: None,
            last_command: Command::default(),
            events: [None; EVENTS],
            next_event: 0,
            saber: SaberState::default(),
            force: ForceState::default(),
            mind: Mind::default(),
            shooting: Shooting::default(),
            pack: Pack::default(),
            pose: Posed::default(),
            trails: [None; 2],
            swing: Swing::default(),
            effects: Effects::default(),
            grace: [None; grace::HELD],
            rest: Rest::default(),
            acting: None,
            gesture: None,
            fallen: None,
            covert: Covert::default(),
            sheath: Sheath::Fight,
            fake_until: 0,
            flourish_ready: 0,
            look: Look::default(),
            hidden: false,
            shield_breaker: false,
            unarmed: Unarmed::default(),
            spawn_player_level: 0,
        }
    }

    /// At full health and a full bar by `sheet`.
    pub fn of(sheet: &Sheet) -> Fighter {
        Fighter::fresh(sheet.max_hp, sheet.pool())
    }

    pub fn alive(&self) -> bool {
        self.life == Life::Alive
    }

    /// Knocked down for `ms` from `now` (`SaberState::knock_down`), unless
    /// it is in a grapple finisher, holding or held. A finisher holds both
    /// characters until it lets them go (`world::grapples`), so no blow,
    /// power, grenade or script knocks them down meanwhile.
    pub fn knock_down(&mut self, now: u64, ms: u64) {
        if self.grapple.is_none() {
            self.saber.knock_down(now, ms);
        }
    }

    /// The fighter as hurt as its template has it. `hit_points` is the
    /// template's current and most hit points
    /// (`module::ObjectData::hit_points`). The fighter starts short of full
    /// by as much as the current hit points are under the most, with at
    /// least 1 hit point left. A template whose current hit points are 0 or
    /// less makes the fighter start dead, with 0 hit points. A template
    /// whose sheet keeps it at 1 hit point or makes it immortal
    /// (`flags::MIN_ONE_HP`, `flags::IMMORTAL`) starts alive instead. No
    /// template of either game's own data has 0 current hit points. The mods
    /// that write 0 use it for corpses laid out as scenery (Mission to
    /// Sleheyron's `dead_cz1`, `dead_bowman` and `deadgamor`).
    pub fn hurt_as(mut self, hit_points: Option<(i32, i32)>, sheet_flags: u16) -> Fighter {
        if let Some((now, most)) = hit_points {
            if now <= 0 && sheet_flags & (flags::MIN_ONE_HP | flags::IMMORTAL) == 0 {
                self.hp = 0;
                self.life = Life::Dead;
            } else {
                let short = most.saturating_sub(now).max(0).saturating_mul(100);
                self.hp = self.hp.saturating_sub(short).max(100);
            }
        }
        self
    }

    /// Its hit points whole, as KOTOR counts them (its scripts and
    /// screens): rounded up while it stands, so one standing with part of a
    /// point left (JA's shares of damage leave hundredths) has 1, never the
    /// 0 a script reads as dead; as they are once it does not stand.
    pub fn whole_hp(&self) -> i32 {
        if self.alive() {
            (self.hp + 99).div_euclid(100).max(1)
        } else {
            self.hp / 100
        }
    }

    /// Whether it may put a hand out at `now` (sim ms) for a Force power.
    /// No hand may be out, its weapon's timer must have run out, and no
    /// item may be in use (`Pack::busy`). A character knocked down has no
    /// free hand, as in JA. A push or a pull (`throwing`) may still come
    /// while it gets up.
    pub fn hand_free(&self, now: u64, throwing: bool) -> bool {
        let saber = &self.saber;
        let down =
            saber.floored() && !(throwing && saber.getup != crate::combat::saber::Getup::Down);
        !down && !self.force.hand_out(now) && self.weapon_wait_ms <= 0 && !self.pack.busy()
    }

    /// Whether its weapon is put away at `now` (sim ms) by who says so
    /// (`Sheath`): its player's holster, or the game's rule (no one it
    /// fights, `COMBAT_MS` past its last blow and its own last attack); a script's
    /// lit saber is out.
    pub fn weapon_away(&self, now: u64) -> bool {
        match self.sheath {
            Sheath::Holstered | Sheath::Holstering => true,
            Sheath::Lit | Sheath::Drawn => false,
            Sheath::Fight => {
                self.target.is_none()
                    && self.combat_until <= now
                    && self.saber.out_until <= now
                    && !self.faking(now)
            }
        }
    }

    /// In TSL's fake combat at `now` (`fake_until`).
    pub fn faking(&self, now: u64) -> bool {
        self.fake_until > now
    }

    /// In combat at `now`: a real fight (`COMBAT_MS` past its last blow) or a fake
    /// one.
    pub fn in_combat(&self, now: u64) -> bool {
        self.combat_until > now || self.faking(now)
    }

    /// A party member down (I30 P11).
    pub fn downed(&self) -> bool {
        self.life == Life::Downed
    }

    /// Debilitated at `now`, as KOTOR's `CSWSCreature::IsDebilitated` has
    /// it (its portrait's `LBL_DEBILATATED`): not standing, held (C11's
    /// hold), or under a KOTOR state but confusion (a creature's or a
    /// droid's, which leave it acting).
    pub fn debilitated(&self, now: u64) -> bool {
        use super::effects::state;
        let force = &self.force;
        !self.alive()
            || force.stunned_until > now
            || (force.state_until > now
                && !matches!(force.state, 0 | state::CONFUSED | state::DROID_CONFUSED))
    }

    /// Whether it can defend itself at `now`: block a blow, or deflect or
    /// reflect a blaster bolt. A character cannot defend while it is dead
    /// or down, held still by a stun or by a KOTOR state that stops it
    /// acting (`ForceState::stunned`: stun, stasis, sleep, a whirlwind, a
    /// choke, horror, a disabled droid and the rest), held by Force Grip,
    /// or knocked down.
    pub fn can_defend(&self, now: u64) -> bool {
        self.alive()
            && !self.force.stunned(now)
            && self.force.gripped_by.is_none()
            && !self.saber.floored()
    }

    /// Dead: no getting up.
    pub fn dead(&self) -> bool {
        self.life == Life::Dead
    }

    /// Goes down at `now` (I30 P11): no hit points left, the blade out, no
    /// one it fights, its effects stripped (`effects::strip`: a poison no
    /// longer ticks on the fallen).
    pub(crate) fn fall(&mut self, now: u64) {
        self.life = Life::Downed;
        self.hp = 0;
        self.fallen = Some(Fallen {
            since_ms: now,
            revive: None,
        });
        self.saber.on = false;
        self.target = None;
        self.shield_breaker = false;
        super::effects::strip(self, now);
    }

    /// Up again at `now` with at least `hp` hundredths (I30 P11), clear of
    /// what took it while down (`effects::strip`): it never gets up only to
    /// fall to the poison that downed it.
    pub(crate) fn rise(&mut self, hp: i32, now: u64) {
        self.life = Life::Alive;
        self.hp = self.hp.max(hp);
        self.fallen = None;
        super::effects::strip(self, now);
    }

    /// Records `event` (its sequence number is set here) over the oldest.
    pub fn record(&mut self, mut event: Event) {
        event.sequence = self.next_event;
        self.next_event = self.next_event.wrapping_add(1);
        self.events[usize::from(event.sequence) % EVENTS] = Some(event);
    }

    pub fn forget_after(&mut self, tick: u64) {
        for slot in &mut self.events {
            if slot.is_some_and(|event| event.tick > tick) {
                *slot = None;
            }
        }
    }

    /// The events newest first.
    pub fn newest(&self) -> impl Iterator<Item = &Event> {
        let next = usize::from(self.next_event);
        (1..=EVENTS)
            .filter_map(move |back| self.events[(next + EVENTS * 2 - back) % EVENTS].as_ref())
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u32(self.hp as u32);
        out.u32(self.fp as u32);
        out.u8(match self.life {
            Life::Alive => 0,
            Life::Dead => 1,
            Life::Downed => 2,
        });
        out.u32(self.weapon_wait_ms as u32);
        out.u8(self.hand);
        out.u64(self.combat_until);
        out.u64(self.pain_until);
        write_fixed(
            out,
            self.last_attacker.as_ref(),
            &(SimId(0), 0),
            |(id, at), out| {
                out.u32(id.0);
                out.u64(*at);
            },
        );
        write_fixed(out, self.faction.as_ref(), &0, |faction, out| {
            out.u8(*faction)
        });
        write_fixed(out, self.target.as_ref(), &SimId(0), encode_id);
        encode_command(&self.last_command, out);
        for event in &self.events {
            write_fixed(out, event.as_ref(), &Event::BLANK, Event::encode);
        }
        out.u16(self.next_event);
        self.saber.encode(out);
        self.force.encode(out);
        self.mind.encode(out);
        self.shooting.encode(out);
        self.pack.encode(out);
        self.pose.encode(out);
        Trail::encode_pair(&self.trails, out);
        self.swing.encode(out);
        self.effects.encode(out);
        grace::encode(&self.grace, out);
        self.rest.encode(out);
        write_fixed(
            out,
            self.acting.as_ref(),
            &Acting::default(),
            Acting::encode,
        );
        write_fixed(out, self.fallen.as_ref(), &Fallen::BLANK, Fallen::encode);
        self.covert.encode(out);
        out.u8(self.sheath.code());
        out.u64(self.fake_until);
        out.u64(self.flourish_ready);
        self.look.encode(out);
        out.u64(self.blasted_ms);
        out.u8(self.stance_set);
        write_fixed(out, self.stance_queued.as_ref(), &0, |set, out| {
            out.u8(*set)
        });
        out.u64(self.punched_at);
        write_fixed(out, self.grapple.as_ref(), &Grapple::BLANK, Grapple::encode);
        out.u8(self.fists.code());
        out.u8(self.grab_pick);
        out.u64(self.swung_at);
        out.u8(u8::from(self.hidden));
        out.u8(u8::from(self.shield_breaker));
        self.unarmed.encode(out);
        Gesture::encode_on(self.gesture.as_ref(), out);
        write_fixed(out, self.finisher.as_ref(), &SimId(0), encode_id);
        out.u8(self.spawn_player_level);
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Fighter, DecodeError> {
        let hp = input.u32()? as i32;
        let fp = input.u32()? as i32;
        let at = input.at();
        let life = match input.u8()? {
            0 => Life::Alive,
            1 => Life::Dead,
            2 => Life::Downed,
            _ => return Err(input.invalid("life", at)),
        };
        let weapon_wait_ms = input.u32()? as i32;
        let hand = input.u8()?;
        let combat_until = input.u64()?;
        let pain_until = input.u64()?;
        let last_attacker = read_fixed(
            input,
            &(SimId(0), 0),
            |input| Ok((SimId(input.u32()?), input.u64()?)),
            "last attacker flag",
        )?;
        let faction = read_fixed(input, &0, |input| input.u8(), "faction flag")?;
        let target = read_fixed(input, &SimId(0), decode_id, "target flag")?;
        let last_command = decode_command(input)?;
        let mut events = [None; EVENTS];
        for slot in &mut events {
            *slot = read_fixed(input, &Event::BLANK, Event::decode, "event flag")?;
        }
        let next_event = input.u16()?;
        let saber = SaberState::decode(input)?;
        let force = ForceState::decode(input)?;
        let mind = Mind::decode(input)?;
        let shooting = Shooting::decode(input)?;
        let pack = Pack::decode(input)?;
        let pose = Posed::decode(input)?;
        let trails = Trail::decode_pair(input)?;
        let swing = Swing::decode(input)?;
        let effects = Effects::decode(input)?;
        let grace = grace::decode(input)?;
        let rest = Rest::decode(input)?;
        let acting = read_fixed(input, &Acting::default(), Acting::decode, "acting flag")?;
        let at = input.at();
        let fallen = read_fixed(input, &Fallen::BLANK, Fallen::decode, "fallen flag")?;
        if (life == Life::Downed) != fallen.is_some() {
            return Err(input.invalid("fallen", at));
        }
        let covert = Covert::decode(input)?;
        let sheath = Sheath::decode(input)?;
        let fake_until = input.u64()?;
        let flourish_ready = input.u64()?;
        let look = Look::decode(input)?;
        // Older snapshots: never blasted.
        let blasted_ms = if input.since(crate::since::snapshot::REEL_NOTES) {
            input.u64()?
        } else {
            0
        };
        // Older snapshots: no stance set, and none waited for.
        let (stance_set, stance_queued) = if input.since(crate::since::snapshot::SIM_STANCE_SETS) {
            (
                input.u8()?,
                read_fixed(input, &0, |input| input.u8(), "stance queued flag")?,
            )
        } else {
            (0, None)
        };
        // Older snapshots: no punch to kick out of.
        let punched_at = if input.since(crate::since::snapshot::FEAT_UNARMED_KICKS) {
            input.u64()?
        } else {
            0
        };
        // Older snapshots: in no grab.
        let at = input.at();
        let grapple = if input.since(crate::since::snapshot::FEAT_UNARMED_GRAPPLES) {
            read_fixed(input, &Grapple::BLANK, Grapple::decode, "grapple flag")?
        } else {
            None
        };
        // A grab under way plays finisher 1, 2 or 3.
        if grapple.is_some_and(|held| held.finisher == 0) {
            return Err(input.invalid("grapple finisher", at));
        }
        // Older snapshots: no attack held or kept, and no grab's keys.
        let (fists, grab_pick) = if input.since(crate::since::snapshot::FEAT_UNARMED_PLAYTEST) {
            let at = input.at();
            let fists = Fists::decode(input.u8()?).ok_or_else(|| input.invalid("fists", at))?;
            let at = input.at();
            let pick = input.u8()?;
            if pick > 3 {
                return Err(input.invalid("grab pick", at));
            }
            (fists, pick)
        } else {
            (Fists::default(), 0)
        };
        // Older snapshots: no baton swing under way.
        let swung_at = if input.since(crate::since::snapshot::FEAT_BATON_SWINGS) {
            input.u64()?
        } else {
            0
        };
        // Older snapshots: drawn.
        let at = input.at();
        let hidden = if input.since(crate::since::snapshot::MOD_COMPAT_2026_11_28) {
            match input.u8()? {
                0 => false,
                1 => true,
                _ => return Err(input.invalid("hidden", at)),
            }
        } else {
            false
        };
        let at = input.at();
        let shield_breaker = if input.since(crate::since::snapshot::FEAT_MISSING_FEATS) {
            match input.u8()? {
                0 => false,
                1 => true,
                _ => return Err(input.invalid("shield breaker", at)),
            }
        } else {
            false
        };
        let unarmed = if input.since(crate::since::snapshot::FEAT_UNARMED_CONTROLS) {
            Unarmed::decode(input)?
        } else {
            Unarmed::default()
        };
        // Older snapshots: no gesture told from the script's animation.
        let gesture = if input.since(crate::since::snapshot::FIX_SEATED_LYING_SCENES) {
            Gesture::decode_on(input)?
        } else {
            None
        };
        let finisher = if input.since(crate::since::snapshot::PHASE5_9C_MODE_SWITCH) {
            read_fixed(input, &SimId(0), decode_id, "finisher flag")?
        } else {
            None
        };
        let spawn_player_level = if input.since(crate::since::snapshot::PHASE5_9H_COMBAT_RULES) {
            input.u8()?
        } else {
            0
        };
        Ok(Fighter {
            hp,
            fp,
            life,
            weapon_wait_ms,
            hand,
            combat_until,
            pain_until,
            punched_at,
            fists,
            grab_pick,
            swung_at,
            last_attacker,
            grapple,
            finisher,
            blasted_ms,
            stance_set,
            stance_queued,
            faction,
            target,
            last_command,
            events,
            next_event,
            saber,
            force,
            mind,
            shooting,
            pack,
            pose,
            trails,
            swing,
            effects,
            grace,
            rest,
            acting,
            gesture,
            fallen,
            covert,
            sheath,
            fake_until,
            flourish_ready,
            look,
            hidden,
            shield_breaker,
            unarmed,
            spawn_player_level,
        })
    }
}

pub(crate) fn encode_id(id: &SimId, out: &mut Writer) {
    out.u32(id.0);
}

pub(crate) fn decode_id(input: &mut Reader) -> Result<SimId, DecodeError> {
    Ok(SimId(input.u32()?))
}

pub(crate) fn encode_command(command: &Command, out: &mut Writer) {
    for angle in command.angles {
        out.u16(angle as u16);
    }
    out.i8(command.forward);
    out.i8(command.right);
    out.i8(command.up);
    out.u16(command.buttons);
    out.u8(command.weapon);
    out.u16(command.force);
    out.u8(command.reply);
    for step in command.aim {
        out.i8(step);
    }
    out.u8(command.holds);
    out.varint(command.extra);
}

pub(crate) fn decode_command(input: &mut Reader) -> Result<Command, DecodeError> {
    let mut angles = [0i16; 3];
    for angle in &mut angles {
        *angle = input.u16()? as i16;
    }
    Ok(Command {
        angles,
        forward: input.i8()?,
        right: input.i8()?,
        up: input.i8()?,
        buttons: input.u16()?,
        weapon: input.u8()?,
        // Before two bytes, one: the same row (none past 254 could be
        // selected, and 255 was the pull it still is).
        force: match input.since(crate::since::snapshot::FIX_FORCE_CYCLE) {
            true => input.u16()?,
            false => u16::from(input.u8()?),
        },
        reply: input.u8()?,
        aim: [input.i8()?, input.i8()?, input.i8()?],
        holds: match input.since(crate::since::snapshot::SABER_MODES) {
            true => input.u8()?,
            false => 0,
        },
        extra: match input.since(crate::since::snapshot::FEAT_MODDING_PHASE_2B) {
            true => input.varint()?,
            false => 0,
        },
    })
}

/// The probes of `Fighter::forget_after` (`kjk sim probes`, group "event
/// clock").
#[cfg(feature = "probes")]
pub fn event_clock_probes() -> crate::probe::Checks {
    use crate::probe::check;
    let stamped = |ticks: &[u64]| {
        let mut fighter = Fighter::fresh(10, 10);
        for &tick in ticks {
            fighter.record(Event {
                tick,
                ..Event::BLANK
            });
        }
        fighter
    };
    let kept = |fighter: &Fighter| fighter.newest().map(|event| event.tick).collect::<Vec<_>>();
    let mut cases = Vec::new();
    let mut fighter = stamped(&[10, 90, 500, 400]);
    let sequence = fighter.next_event;
    fighter.forget_after(100);
    cases.push((
        "events stamped past the tick are dropped",
        check(kept(&fighter) == [90, 10], format!("{:?}", kept(&fighter))),
    ));
    cases.push((
        "dropping events keeps the sequence count",
        check(
            fighter.next_event == sequence,
            format!("{}", fighter.next_event),
        ),
    ));
    let mut fighter = stamped(&[10, 100]);
    fighter.forget_after(100);
    cases.push((
        "an event stamped at the tick is kept",
        check(kept(&fighter) == [100, 10], format!("{:?}", kept(&fighter))),
    ));
    let held_hit = |tick: u64| grace::Held {
        by: SimId(2),
        tick,
        wait: 3,
        hand: 0,
        style: crate::combat::saber::Style::Fast,
        share: 100,
        cadence_ms: 100,
        point: [0.0; 3],
        direction: [0.0; 3],
        swung: crate::combat::saber::Move::READY,
    };
    let mut fighter = Fighter::fresh(10, 10);
    fighter.grace[0] = Some(held_hit(500));
    fighter.grace[1] = Some(held_hit(90));
    let until = |slot: usize| fighter.grace[slot].map(|held| held.restamped(100).until());
    cases.push((
        "a held blow stamped past the tick lands within its wait",
        check(
            until(0) == Some(103) && until(1) == Some(93),
            format!("{:?}, {:?}", until(0), until(1)),
        ),
    ));
    let bolt = |tick: u64| crate::combat::missiles::Held {
        target: SimId(2),
        tick,
        wait: 3,
    };
    let (ahead, behind) = (bolt(500).restamped(100), bolt(90).restamped(100));
    cases.push((
        "a held bolt stamped past the tick ends within its wait",
        check(
            ahead.until() == 103 && behind.until() == 93,
            format!("{}, {}", ahead.until(), behind.until()),
        ),
    ));
    cases
}
