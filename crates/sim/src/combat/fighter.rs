//! What changes about a character in a fight: its hit points and second
//! bar (Force or stamina points; hundredths, `docs/COMBAT.md`,
//! C7), whether it lives, its weapon's timer, the timers pain and
//! combat keep, who hurt it last, and a short ring of what happened to it,
//! which render and scripts read.
//! Carried whole in every snapshot.

use crate::combat::ai::{Mind, MindWire as _};
use crate::combat::effects::{Effects, EffectsWire as _};
use crate::combat::force::{ForceState, ForceStateWire as _};
use crate::combat::gesture::{Gesture, GestureWire as _};
use crate::combat::grab::Grapple;
use crate::combat::idle::{Acting, ActingWire as _, Rest};
use crate::combat::items::{Pack, PackWire as _};
use crate::combat::saber::blades::{Posed, PosedWire as _, Trail};
use crate::combat::saber::grace;
use crate::combat::saber::sweep::Swing;
use crate::combat::saber::{SaberState, SaberStateWire as _};
use crate::combat::sheet::Delivery;
use crate::combat::specials::{Shooting, ShootingWire as _};
use crate::input::Command;
use crate::snapshot::SimId;
use crate::wire::{DecodeError, Reader, Writer, read_fixed, write_fixed};

pub use sim_world::combat::damage::{Outcome, Visual};
pub use sim_world::combat::fighter::{
    Covert, EVENTS, Event, Fallen, Fighter, Fists, HELD, Life, Look, Revive, Sheath, Unarmed,
};
pub use sim_world::combat::hold::{ActorLock, Faint};
pub use sim_world::location::Location;

/// The bit of the byte for `life` that says that a hold follows at the end of the fighter.
const HAS_LOCK: u8 = 0x80;

fn encode_event(event: &Event, out: &mut Writer) {
    out.u16(event.sequence);
    out.u64(event.tick);
    write_fixed(out, event.by.as_ref(), &SimId(0), encode_id);
    out.u8(event.result as u8);
    out.u8(event.location as u8);
    out.u32(event.damage as u32);
    write_fixed(out, event.weapon.as_ref(), &Delivery::Unarmed, |d, out| {
        out.u8(d.index())
    });
    write_fixed(out, event.at.as_ref(), &[0; 3], |at, out| {
        for v in at {
            out.u32(*v as u32);
        }
    });
    write_fixed(out, event.visual.as_ref(), &Visual::BLANK, Visual::encode);
    out.u8(u8::from(event.wild));
}

fn decode_event(input: &mut Reader) -> Result<Event, DecodeError> {
    let sequence = input.u16()?;
    let tick = input.u64()?;
    let by = read_fixed(input, &SimId(0), decode_id, "event source flag")?;
    let at = input.at();
    let result = Outcome::from_index(input.u8()?).ok_or(input.invalid("event result", at))?;
    let at = input.at();
    let location = Location::from_index(input.u8()?).ok_or(input.invalid("event location", at))?;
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
    let visual = read_fixed(
        input,
        &Visual::BLANK,
        |r| Visual::decode(r),
        "event visual flag",
    )?;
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

fn decode_delivery(input: &mut Reader) -> Result<Delivery, DecodeError> {
    let at = input.at();
    Delivery::from_index(input.u8()?).ok_or(input.invalid("event weapon", at))
}

pub(crate) trait FighterSimExt {
    fn fall(&mut self, now: u64);
    fn rise(&mut self, hp: i32, now: u64);
    fn encode(&self, out: &mut Writer);
    fn decode(input: &mut Reader) -> Result<Fighter, DecodeError>;
}

impl FighterSimExt for Fighter {
    /// Goes down at `now` (I30 P11): no hit points left, the blade out, no
    /// one it fights, its effects stripped (`effects::strip`: a poison no
    /// longer ticks on the fallen).
    fn fall(&mut self, now: u64) {
        self.life = Life::Downed;
        self.hp = 0;
        self.fallen = Some(Fallen {
            since_ms: now,
            revive: None,
        });
        (self.faint, self.lock) = (None, None);
        self.saber.on = false;
        self.target = None;
        self.shield_breaker = false;
        super::effects::strip(self, now);
    }

    /// Up again at `now` with at least `hp` hundredths (I30 P11), clear of
    /// what took it while down (`effects::strip`): it never gets up only to
    /// fall to the poison that downed it.
    fn rise(&mut self, hp: i32, now: u64) {
        self.life = Life::Alive;
        self.hp = self.hp.max(hp);
        (self.fallen, self.faint) = (None, None);
        super::effects::strip(self, now);
    }

    fn encode(&self, out: &mut Writer) {
        out.u32(self.hp as u32);
        out.u32(self.fp as u32);
        let life = match self.life {
            Life::Alive => 0,
            Life::Dead => 1,
            Life::Downed => 2,
            Life::Unconscious => 3,
        };
        out.u8(life | if self.lock.is_some() { HAS_LOCK } else { 0 });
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
            write_fixed(out, event.as_ref(), &Event::BLANK, encode_event);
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
        if let Some(faint) = &self.faint {
            faint.encode(out);
        }
        if let Some(lock) = &self.lock {
            lock.encode(out);
        }
    }

    fn decode(input: &mut Reader) -> Result<Fighter, DecodeError> {
        let hp = input.u32()? as i32;
        let fp = input.u32()? as i32;
        let at = input.at();
        let code = input.u8()?;
        // Older snapshots have neither an unconscious character nor one that a mod holds.
        let has_holds = input.since(crate::since::snapshot::M5_SPACE_VEHICLES_SHIPS);
        let has_lock = has_holds && code & HAS_LOCK != 0;
        let life = match code & if has_holds { !HAS_LOCK } else { u8::MAX } {
            0 => Life::Alive,
            1 => Life::Dead,
            2 => Life::Downed,
            3 if has_holds => Life::Unconscious,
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
            *slot = read_fixed(input, &Event::BLANK, decode_event, "event flag")?;
        }
        let next_event = input.u16()?;
        let saber = SaberState::decode(input)?;
        let force = ForceState::decode(input)?;
        let mind = Mind::decode(input)?;
        let shooting = Shooting::decode(input)?;
        let pack = Pack::decode(input)?;
        let pose = Posed::decode(input)?;
        let trails = Trail::decode_pair(input)?;
        let has_pass_times = input.since(crate::since::snapshot::FIX_KATA_HITS);
        let swing = Swing::decode_versioned(input, has_pass_times)?;
        let effects = Effects::decode(input)?;
        let grace = grace::decode(input)?;
        let rest = Rest::decode(input)?;
        let acting = read_fixed(input, &Acting::default(), Acting::decode, "acting flag")?;
        let at = input.at();
        let fallen = read_fixed(input, &Fallen::BLANK, |r| Fallen::decode(r), "fallen flag")?;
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
            read_fixed(
                input,
                &Grapple::BLANK,
                |r| Grapple::decode(r),
                "grapple flag",
            )?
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
        let at = input.at();
        let faint = match life {
            Life::Unconscious => Some(Faint::decode(input)?),
            Life::Alive | Life::Dead | Life::Downed => None,
        };
        let lock = match has_lock {
            true => Some(ActorLock::decode(input)?),
            false => None,
        };
        if lock.is_some() && life == Life::Dead {
            return Err(input.invalid("a hold of a dead character", at));
        }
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
            faint,
            lock,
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
    out.u16(command.holds);
    out.varint(command.extra);
    out.varint(u64::from(command.vehicle_axes.0));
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
        holds: crate::input::held_flags(input, input.since(crate::since::snapshot::SABER_MODES))?,
        extra: match input.since(crate::since::snapshot::FEAT_MODDING_PHASE_2B) {
            true => input.varint()?,
            false => 0,
        },
        vehicle_axes: match input.since(crate::since::snapshot::M5_SPACE_VEHICLES_SHIPS) {
            true => crate::input::vehicle_axes(input)?,
            false => Default::default(),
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
