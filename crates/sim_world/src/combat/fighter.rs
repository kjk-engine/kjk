//! Mutable character combat state ([`Fighter`]) and the [`Fighting`] ECS
//! component.

use crate::math::DetFloat as _;
use bevy_ecs::prelude::Component;
use sim_core::SimId;

use super::ai::Mind;
use super::damage::{DEATH_BLOW, Outcome, Visual};
use super::effects::{Effects, state};
use super::force::ForceState;
use super::gesture::Gesture;
use super::grab::Grapple;
use super::hold::{ActorLock, Faint};
use super::idle::{Acting, Rest};
use super::items::Pack;
use super::sheet::{Delivery, Sheet, flags};
use super::specials::Shooting;
use crate::input::Command;
use crate::location::Location;
use crate::saber::blades::{Posed, Trail};
use crate::saber::grace::{self, Grace};
use crate::saber::sweep::Swing;
use crate::saber::{Getup, SaberState};

/// Whether a character acts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Life {
    Alive,
    Dead,
    Downed,
    /// Lies on the ground and takes no part in the fight, but is not dead ([`Faint`]). Only mods
    /// bring this about.
    Unconscious,
}

/// A downed party member's fall: when, and who is reviving it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fallen {
    pub since_ms: u64,
    pub revive: Option<Revive>,
}

/// A player holding use on a downed party member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Revive {
    pub by: SimId,
    pub from_ms: u64,
    pub needs_ms: u32,
}

impl Revive {
    pub const BLANK: Revive = Revive {
        by: SimId(0),
        from_ms: 0,
        needs_ms: 0,
    };

    /// How far along it is at `now_ms`, 0 to 1.
    #[inline]
    pub fn done(&self, now_ms: u64) -> f32 {
        let held = now_ms.saturating_sub(self.from_ms) as f32;
        (held / self.needs_ms.max(1) as f32).fmin(1.0)
    }

    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        out.u32(self.by.0);
        out.u64(self.from_ms);
        out.u32(self.needs_ms);
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Revive, sim_core::wire::DecodeError> {
        Ok(Revive {
            by: SimId(input.u32()?),
            from_ms: input.u64()?,
            needs_ms: input.u32()?,
        })
    }
}

impl Fallen {
    pub const BLANK: Fallen = Fallen {
        since_ms: 0,
        revive: None,
    };

    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        out.u64(self.since_ms);
        crate::write_fixed(out, self.revive.as_ref(), &Revive::BLANK, Revive::encode);
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Fallen, sim_core::wire::DecodeError> {
        Ok(Fallen {
            since_ms: input.u64()?,
            revive: crate::read_fixed(input, &Revive::BLANK, Revive::decode, "revive flag")?,
        })
    }
}

/// One thing that happened to a character, for render and scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Event {
    pub sequence: u16,
    pub tick: u64,
    pub by: Option<SimId>,
    pub result: Outcome,
    pub location: Location,
    pub damage: i32,
    pub weapon: Option<Delivery>,
    pub at: Option<[i32; 3]>,
    pub visual: Option<Visual>,
    pub wild: bool,
}

/// How many events a fighter keeps.
pub const EVENTS: usize = 8;

impl Event {
    pub const BLANK: Event = Event {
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

    /// Hit points shown by the combat log and floating numbers.
    #[inline]
    pub fn whole_damage(&self) -> Option<i32> {
        (self.damage != DEATH_BLOW).then(|| ((i64::from(self.damage) + 50) / 100) as i32)
    }

    /// `point` (units) as an event keeps it.
    #[inline]
    pub fn units(point: [f32; 3]) -> [i32; 3] {
        point.map(|v| v.round() as i32)
    }

    /// A visual effect shown at step `tick`, by `by`, at `at` (units).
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
    #[inline]
    pub fn point(&self) -> Option<[f32; 3]> {
        self.at.map(|at| at.map(|v| v as f32))
    }
}

/// The attack button and punch chain state for bare hands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Fists {
    pub held: bool,
    pub queued: bool,
    pub finisher: u8,
    pub style: u8,
    pub count: u8,
}

impl Fists {
    pub const STYLES: u8 = 3;
    pub const FINISHERS: u8 = 3;
    const COUNTS: u8 = 4;

    #[inline]
    pub fn finishing(self) -> bool {
        self.finisher > 0
    }

    #[inline]
    pub fn code(self) -> u8 {
        let flags = u8::from(self.held) | u8::from(self.queued) << 1;
        flags | self.style << 2 | self.count << 4 | self.finisher << 6
    }

    #[inline]
    pub fn decode(code: u8) -> Option<Fists> {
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

/// Unarmed kick and grab state carried on `Fighter`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Unarmed {
    pub kick_held: bool,
    pub kick_dir: u8,
    pub kick_guard_until: u64,
    pub stagger_guard_until: u64,
    pub grab_guard_until: u64,
    pub kick_charge_ms: u16,
    pub kick_power_ms: u16,
}

impl Unarmed {
    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        out.u8(u8::from(self.kick_held) | ((self.kick_dir & 0b11) << 1));
        out.u64(self.kick_guard_until);
        out.u64(self.stagger_guard_until);
        out.u64(self.grab_guard_until);
        out.u16(self.kick_charge_ms);
        out.u16(self.kick_power_ms);
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Unarmed, sim_core::wire::DecodeError> {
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

/// What scripts made of a body for good (`ChangeObjectAppearance`,
/// `DuplicateHeadAppearance`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Look {
    pub appearance: Option<u16>,
    pub head: Option<u8>,
}

impl Look {
    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        crate::write_fixed(out, self.appearance.as_ref(), &0, |row, out| out.u16(*row));
        crate::write_fixed(out, self.head.as_ref(), &0, |row, out| out.u8(*row));
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Look, sim_core::wire::DecodeError> {
        Ok(Look {
            appearance: crate::read_fixed(input, &0, |input| input.u16(), "appearance flag")?,
            head: crate::read_fixed(input, &0, |input| input.u8(), "head flag")?,
        })
    }
}

/// `Fighter::fake_until` held until a script lets go.
pub const HELD: u64 = u64::MAX;

/// Who says whether a fighter's weapon is out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sheath {
    #[default]
    Fight,
    Holstered,
    Lit,
    Holstering,
    Drawn,
}

impl Sheath {
    #[inline]
    pub fn code(self) -> u8 {
        self as u8
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Sheath, sim_core::wire::DecodeError> {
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

/// Stealth and the skill buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Covert {
    pub stealth: bool,
    pub held: u16,
    pub opener_until: u64,
}

impl Covert {
    /// An attack leaves at `now` (sim ms): opens the Sneak Attack window if in
    /// stealth mode.
    #[inline]
    pub fn attacked(&mut self, now: u64) {
        if self.stealth {
            self.opener_until = now + rules::stealth::mode::OPENER_MS;
        }
    }

    pub fn encode(&self, out: &mut sim_core::wire::Writer) {
        out.u8(u8::from(self.stealth));
        out.u16(self.held);
        out.u64(self.opener_until);
    }

    pub fn decode(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<Covert, sim_core::wire::DecodeError> {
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

/// What changes about a character in a fight. Carried whole in every snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fighter {
    pub hp: i32,
    pub fp: i32,
    pub life: Life,
    pub weapon_wait_ms: i32,
    pub hand: u8,
    pub combat_until: u64,
    pub pain_until: u64,
    pub punched_at: u64,
    pub fists: Fists,
    pub grab_pick: u8,
    pub swung_at: u64,
    pub last_attacker: Option<(SimId, u64)>,
    pub grapple: Option<Grapple>,
    pub finisher: Option<SimId>,
    pub blasted_ms: u64,
    pub stance_set: u8,
    pub stance_queued: Option<u8>,
    pub faction: Option<u8>,
    pub target: Option<SimId>,
    pub last_command: Command,
    pub events: [Option<Event>; EVENTS],
    pub next_event: u16,
    pub saber: SaberState,
    pub force: ForceState,
    pub mind: Mind,
    pub shooting: Shooting,
    pub pack: Pack,
    pub pose: Posed,
    pub trails: [Option<Trail>; 2],
    pub swing: Swing,
    pub effects: Effects,
    pub grace: Grace,
    pub rest: Rest,
    pub acting: Option<Acting>,
    pub gesture: Option<Gesture>,
    pub fallen: Option<Fallen>,
    /// Set exactly while `life` is [`Life::Unconscious`].
    pub faint: Option<Faint>,
    /// An interaction holds the character.
    pub lock: Option<ActorLock>,
    pub covert: Covert,
    pub sheath: Sheath,
    pub fake_until: u64,
    pub flourish_ready: u64,
    pub look: Look,
    pub hidden: bool,
    pub shield_breaker: bool,
    pub unarmed: Unarmed,
    pub spawn_player_level: u8,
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
            faint: None,
            lock: None,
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

    #[inline]
    pub fn alive(&self) -> bool {
        self.life == Life::Alive
    }

    /// Knocked down for `ms` from `now`, unless in a grapple finisher.
    #[inline]
    pub fn knock_down(&mut self, now: u64, ms: u64) {
        if !self.is_held() {
            self.saber.knock_down(now, ms);
        }
    }

    /// The fighter as hurt as its template has it.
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

    /// Its hit points whole, as KOTOR counts them.
    #[inline]
    pub fn whole_hp(&self) -> i32 {
        if self.alive() {
            (self.hp + 99).div_euclid(100).max(1)
        } else {
            self.hp / 100
        }
    }

    /// Whether it may put a hand out at `now` (sim ms) for a Force power.
    #[inline]
    pub fn hand_free(&self, now: u64, throwing: bool) -> bool {
        let saber = &self.saber;
        let down = saber.floored() && !(throwing && saber.getup != Getup::Down);
        !down && !self.force.hand_out(now) && self.weapon_wait_ms <= 0 && !self.pack.busy()
    }

    /// Whether its weapon is put away at `now` (sim ms).
    #[inline]
    pub fn weapon_away(&self, now: u64) -> bool {
        match self.sheath {
            Sheath::Holstered | Sheath::Holstering => true,
            Sheath::Lit | Sheath::Drawn => false,
            Sheath::Fight => self.target.is_none() && !self.fighting(now),
        }
    }

    /// Whether it fights at `now` (sim ms): it hit, was hit or attacked
    /// within the last `COMBAT_MS`. A weapon in the hand alone is no fight.
    /// The hand keeps the weapon after a surrender, for as long as somebody
    /// still targets the character.
    #[inline]
    pub fn fighting(&self, now: u64) -> bool {
        self.in_combat(now) || self.saber.out_until > now
    }

    #[inline]
    pub fn faking(&self, now: u64) -> bool {
        self.fake_until > now
    }

    #[inline]
    pub fn in_combat(&self, now: u64) -> bool {
        self.combat_until > now || self.faking(now)
    }

    #[inline]
    pub fn downed(&self) -> bool {
        self.life == Life::Downed
    }

    #[inline]
    pub fn unconscious(&self) -> bool {
        self.life == Life::Unconscious
    }

    /// Whether a move with another character holds this one, so that it cannot do anything else.
    /// It is a grab of the unarmed fight or an interaction of a mod.
    #[inline]
    pub fn is_held(&self) -> bool {
        self.grapple.is_some() || self.lock.is_some()
    }

    #[inline]
    pub fn debilitated(&self, now: u64) -> bool {
        let force = &self.force;
        !self.alive()
            || force.stunned_until > now
            || (force.state_until > now
                && !matches!(force.state, 0 | state::CONFUSED | state::DROID_CONFUSED))
    }

    #[inline]
    pub fn can_defend(&self, now: u64) -> bool {
        self.alive()
            && !self.force.stunned(now)
            && self.force.gripped_by.is_none()
            && !self.saber.floored()
    }

    #[inline]
    pub fn dead(&self) -> bool {
        self.life == Life::Dead
    }

    /// Records `event` (its sequence number is set here) over the oldest.
    #[inline]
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
}

/// A character's fight: players and creatures.
#[derive(Component)]
pub struct Fighting(pub Fighter);

/// Extends the saber-out timer by `COMBAT_MS` and takes a holstered weapon out.
#[inline]
pub fn keep_out(fighter: &mut Fighter, now: u64) {
    fighter.saber.out_until = now + ::rules::combat::timing::COMBAT_MS;
    if matches!(fighter.sheath, Sheath::Holstered | Sheath::Holstering) {
        fighter.sheath = Sheath::Fight;
    }
}
