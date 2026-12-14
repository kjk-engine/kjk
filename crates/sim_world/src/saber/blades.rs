//! Server skeleton playback state and blade trail types carried on `Fighter`.

use crate::math::{self, Vec3};
use crate::motion::{Anim, AnimTable, MotionState};
use crate::saber::look::{self, Doing};
use crate::saber::{Kit, SaberState, Style};
use crate::skeleton::stance;
use crate::skeleton::{
    self, Blade, BladeId, Hand, Placement, Playback, Played, Pose, Sequence, SkeletonData,
    StanceSets, Wield, sequence,
};

/// One part as the server's skeleton plays it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    pub anim: Anim,
    pub flip: bool,
    pub playback: Playback,
    pub plays: Played,
}

impl Shown {
    /// Whether this part's playback or blend names a frame at or past `lent`.
    pub fn reads_lent(&self, lent: i32) -> bool {
        let at = |frame: i32| frame >= lent;
        let playback = self.playback;
        at(playback.start_frame)
            || playback.end_frame > lent
            || playback.blend.is_some_and(|b| {
                at(b.frame as i32)
                    || at(b.next)
                    || b.under.is_some_and(|under| {
                        at(under.frame as i32)
                            || at(under.next)
                            || at(under.start.current)
                            || at(under.start.next)
                    })
            })
    }
}

/// What a fighter's stance asks of its pose this tick. There is none under
/// JA's rules. `sets` are the level's stance sets (none for a level without
/// them), `set` is the fighter's set (0 for none), and `wield` is what it
/// shows: its blade lit or not, its held block, and a perfect parry.
#[derive(Debug, Clone, Copy)]
pub struct Stance<'a> {
    pub sets: Option<&'a StanceSets>,
    pub set: u8,
    pub wield: Wield,
}

impl Stance<'_> {
    /// What the legs and the torso play in place of `anims` (legs, torso).
    /// None is the animation's own sequence.
    fn resolve(&self, anims: [Anim; 2], table: &AnimTable) -> [Option<(Played, Sequence)>; 2] {
        match self.sets {
            Some(sets) => sets.resolve(self.set, self.wield, anims, table),
            None => stance::resolve_plain(self.wield, anims, table),
        }
    }
}

/// What the server's copy of a character's skeleton plays.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Posed {
    pub legs: Option<Shown>,
    pub torso: Option<Shown>,
}

impl Posed {
    /// Drops every part that plays another sequence than its animation's own,
    /// or whose playback or blend names a frame at or past `lent`.
    pub fn drop_played(&mut self, lent: i32) {
        for part in [&mut self.legs, &mut self.torso] {
            if part.is_some_and(|s| s.plays != Played::OWN || s.reads_lent(lent)) {
                *part = None;
            }
        }
    }

    pub fn follow(
        &mut self,
        ps: &MotionState,
        torso_speed: f32,
        anims: &AnimTable,
        stance: Option<Stance>,
        now: u64,
    ) {
        self.follow_with_rules(ps, torso_speed, anims, stance, now, &::rules::DEFAULTS);
    }

    pub fn follow_with_rules(
        &mut self,
        ps: &MotionState,
        torso_speed: f32,
        anims: &AnimTable,
        stance: Option<Stance>,
        now: u64,
        book: &::rules::RuleBook,
    ) {
        let wanted = stance.map_or([None; 2], |stance| {
            stance.resolve([ps.legs.anim, ps.torso.anim], anims)
        });
        let parry = stance.and_then(|stance| stance.wield.parry);
        let attempt = stance.and_then(|stance| stance.wield.attempt);
        let parry_blend_ms = book.duel.perfect.parry_blend_ms;
        let blend_ms = book.sabers.blades.blend_ms;
        let set = |shown: &mut Option<Shown>,
                   anim: Anim,
                   flip: bool,
                   speed: f32,
                   wanted: Option<(Played, Sequence)>| {
            let plays = wanted.map_or(Played::OWN, |(plays, _)| plays);
            let from = parry
                .filter(|parry| plays.parries_perfectly(parry.index))
                .map(|parry| parry.at as i64)
                .or_else(|| attempt.filter(|_| plays.attempts()).map(|at| at as i64));
            if let (Some(at), Some(s)) = (from, shown.as_mut())
                && s.plays == plays
                && s.playback.start_ms == at
            {
                s.anim = anim;
                s.flip = flip;
                return;
            }
            let same = shown.filter(|s| s.anim == anim && s.flip == flip);
            if from.is_none() && same.is_some_and(|s| s.plays == plays) {
                return;
            }
            let old = shown.map(|s| s.playback);
            let played = wanted.map_or_else(|| sequence(anims.get(anim)), |(_, played)| played);
            // A clip slower than JA's (the split kick) is slowed on the
            // skeleton too, so it lasts as long as the sim holds it.
            let (speed, blend) = match from {
                Some(_) => (1.0, parry_blend_ms),
                None => (speed * crate::motion::clip_speed(anim), blend_ms),
            };
            let mut playback = Playback::set(old.as_ref(), &played, speed, now as i64, blend, None);
            match (from, same) {
                (Some(at), _) => playback.start_ms = at,
                (None, Some(same)) => playback.start_ms = same.playback.start_ms,
                (None, None) => {}
            }
            *shown = Some(Shown {
                anim,
                flip,
                playback,
                plays,
            });
        };
        set(&mut self.legs, ps.legs.anim, ps.legs.flip, 1.0, wanted[0]);
        set(
            &mut self.torso,
            ps.torso.anim,
            ps.torso.flip,
            torso_speed,
            wanted[1],
        );
    }

    pub fn freeze(&mut self, anim: Anim, frame: i32, anims: &AnimTable, now: u64) {
        self.freeze_with_rules(anim, frame, anims, now, &::rules::DEFAULTS);
    }

    pub fn freeze_with_rules(
        &mut self,
        anim: Anim,
        frame: i32,
        anims: &AnimTable,
        now: u64,
        book: &::rules::RuleBook,
    ) {
        let held = |shown: &Option<Shown>| {
            shown.is_some_and(|s| s.anim == anim && s.playback.start_frame == frame)
        };
        if held(&self.legs) && held(&self.torso) {
            return;
        }
        let info = anims.get(anim);
        let one = Sequence {
            first_frame: frame,
            frames: 1,
            frame_lerp: info.frame_lerp.abs().max(1),
            looping: false,
        };
        let blend_ms = book.sabers.blades.blend_ms;
        for part in [&mut self.legs, &mut self.torso] {
            let old = part.map(|s| s.playback);
            let playback = Playback::set(old.as_ref(), &one, 1.0, now as i64, blend_ms, None);
            // The restart bit is left as it was: a lock's parts go back to
            // what the player plays when it ends.
            let flip = part.is_some_and(|s| s.flip);
            *part = Some(Shown {
                anim,
                flip,
                playback,
                plays: Played::OWN,
            });
        }
    }

    pub fn pose(
        &self,
        data: &SkeletonData,
        ps: &MotionState,
        (saber, alive): (&SaberState, bool),
        now: u64,
    ) -> Option<(Pose, f32)> {
        self.pose_with_rules(data, ps, (saber, alive), now, &::rules::DEFAULTS)
    }

    pub fn pose_with_rules(
        &self,
        data: &SkeletonData,
        ps: &MotionState,
        (saber, alive): (&SaberState, bool),
        now: u64,
        book: &::rules::RuleBook,
    ) -> Option<(Pose, f32)> {
        let (legs, torso) = (self.legs?, self.torso?);
        let bare = Pose {
            legs: legs.playback,
            torso: torso.playback,
            look: None,
        };
        let doing = Doing {
            anims: [legs.anim, torso.anim],
            special_move: saber.in_special(),
            locked: saber.locked(now),
            alive,
        };
        let facing = look::facing_with_rules(
            ps,
            doing,
            || skeleton::motion(data, &bare, now as i64),
            book,
        );
        Some((
            Pose {
                look: Some(facing.look),
                ..bare
            },
            facing.legs_yaw,
        ))
    }
}

/// A blade's place at a tick: where it leaves the hilt and which way it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trail {
    pub muzzle: Vec3,
    pub direction: Vec3,
    /// When it was there (sim ms).
    pub at_ms: u64,
}

pub const BLANK_TRAIL: Trail = Trail {
    muzzle: [0.0; 3],
    direction: [0.0; 3],
    at_ms: 0,
};

impl Trail {
    pub fn encode_pair(trails: &[Option<Trail>; 2], out: &mut sim_core::wire::Writer) {
        for trail in trails {
            crate::write_fixed(out, trail.as_ref(), &BLANK_TRAIL, |trail, out| {
                for value in trail.muzzle.iter().chain(&trail.direction) {
                    out.f32(*value);
                }
                out.u64(trail.at_ms);
            });
        }
    }

    pub fn decode_pair(
        input: &mut sim_core::wire::ByteReader<'_>,
    ) -> Result<[Option<Trail>; 2], sim_core::wire::DecodeError> {
        let read = |input: &mut sim_core::wire::ByteReader<'_>| {
            let mut values = [0.0f32; 6];
            for value in &mut values {
                *value = input.f32()?;
            }
            Ok(Trail {
                muzzle: [values[0], values[1], values[2]],
                direction: [values[3], values[4], values[5]],
                at_ms: input.u64()?,
            })
        };
        Ok([
            crate::read_fixed(input, &BLANK_TRAIL, read, "trail flag")?,
            crate::read_fixed(input, &BLANK_TRAIL, read, "trail flag")?,
        ])
    }
}

/// The JA sabers stored in skeleton data, in load order.
pub const SABERS: [&str; 2] = ["single_1", "dual_1"];
/// Index of the single saber in [`SABERS`].
pub const SINGLE: usize = 0;
/// Index of the double-bladed saber in [`SABERS`].
pub const STAFF: usize = 1;

/// Stand-in length of a single melee weapon blade in JA units.
pub const MELEE_LENGTH: f32 = ::rules::sabers::blades::MELEE_LENGTH;
/// Stand-in length of each end of a melee staff in JA units.
pub const MELEE_STAFF_LENGTH: f32 = ::rules::sabers::blades::MELEE_STAFF_LENGTH;
/// Maximum age in milliseconds for a blade trail to remain fresh.
pub const TRAIL_MS: u64 = ::rules::sabers::blades::TRAIL_MS;
/// Length of a short lightsaber blade as a fraction of a regular blade.
pub const SHORT_SABER_SHARE: f32 = ::rules::sabers::blades::SHORT_SABER / 100.0;

/// Returns the forward placement push factor per unit of speed under default rules.
#[inline]
pub fn push_per_speed(msec: u32) -> f32 {
    push_per_speed_with_rules(msec, &::rules::DEFAULTS)
}

/// [`push_per_speed`] reading a live [`rules::RuleBook`].
#[inline]
pub fn push_per_speed_with_rules(msec: u32, book: &::rules::RuleBook) -> f32 {
    book.sabers.blades.push_frames * msec as f32 / 1000.0
}

/// One active blade slot attached to a character's hand.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub id: BladeId,
    pub stand_in: Option<f32>,
    pub short: bool,
}

impl Slot {
    /// Returns the blade length in JA units under default rules.
    #[inline]
    pub fn length(&self, full: Option<f32>) -> Option<f32> {
        self.length_with_rules(full, &::rules::DEFAULTS)
    }

    /// [`Slot::length`] reading a live [`rules::RuleBook`].
    #[inline]
    pub fn length_with_rules(&self, full: Option<f32>, book: &::rules::RuleBook) -> Option<f32> {
        let share = if self.short {
            book.sabers.blades.short_saber / 100.0
        } else {
            1.0
        };
        self.stand_in.or(full.map(|full| full * share))
    }
}

/// Returns the active blade slots for `hand` under default rules.
#[inline]
pub fn slots(kit: &Kit, saber: &SaberState, hand: u8) -> [Option<Slot>; 2] {
    slots_with_rules(kit, saber, hand, &::rules::DEFAULTS)
}

/// [`slots`] reading a live [`rules::RuleBook`].
#[inline]
pub fn slots_with_rules(
    kit: &Kit,
    saber: &SaberState,
    hand: u8,
    book: &::rules::RuleBook,
) -> [Option<Slot>; 2] {
    let blades = &book.sabers.blades;
    let Some(blade) = kit.blade(hand) else {
        return [None; 2];
    };
    if !saber.on {
        return [None; 2];
    }
    let other = kit.blade(1 - hand.min(1)).unwrap_or(blade);
    let slot = |hand, saber, which, staff| {
        let blade = if hand == Hand::Left { other } else { blade };
        let stand_in = (!blade.saber).then_some(if staff {
            blades.melee_staff_length
        } else {
            blades.melee_length
        });
        Some(Slot {
            id: BladeId {
                hand,
                saber,
                blade: which,
            },
            stand_in,
            short: blade.saber && blade.short,
        })
    };
    let second = !saber.second_off;
    let away = saber.thrown.is_some();
    if blade.double {
        if away {
            return [None; 2];
        }
        [
            slot(Hand::Right, STAFF, 0, true),
            second.then(|| slot(Hand::Right, STAFF, 1, true)).flatten(),
        ]
    } else if kit.forced_style(hand) == Some(Style::Dual) {
        [
            (!away)
                .then(|| slot(Hand::Right, SINGLE, 0, false))
                .flatten(),
            second.then(|| slot(Hand::Left, SINGLE, 0, false)).flatten(),
        ]
    } else if away {
        [None; 2]
    } else {
        [slot(Hand::Right, SINGLE, 0, false), None]
    }
}

/// Wraps an angle in degrees into `(-180, 180]` by whole turns.
#[inline]
pub fn normalize_180(angle: f32) -> f32 {
    let mut angle = angle;
    while angle > 180.0 {
        angle -= 360.0;
    }
    while angle <= -180.0 {
        angle += 360.0;
    }
    angle
}

/// Computes skeleton placement for `ps` pushed ahead along velocity under default rules.
#[inline]
pub fn placement(ps: &MotionState, msec: u32, legs_yaw: f32) -> Placement {
    placement_with_rules(ps, msec, legs_yaw, &::rules::DEFAULTS)
}

/// [`placement`] reading a live [`rules::RuleBook`].
#[inline]
pub fn placement_with_rules(
    ps: &MotionState,
    msec: u32,
    legs_yaw: f32,
    book: &::rules::RuleBook,
) -> Placement {
    Placement::ahead(
        ps.origin,
        ps.velocity,
        push_per_speed_with_rules(msec, book),
        legs_yaw,
    )
}

/// Evaluates `slot`'s blade world-space geometry at `now`.
#[inline]
pub fn place(
    data: &SkeletonData,
    pose: &Pose,
    now: u64,
    placement: &Placement,
    slot: &Slot,
) -> Option<Blade> {
    let length = slot.length(data.saber_blade(slot.id).map(|b| b.length))?;
    let bolt = skeleton::bolt(data, pose, now as i64, skeleton::Bolt::Blade(slot.id))?;
    Some(Blade::of(&skeleton::world(&bolt, placement), length))
}

/// A blade now and its fresh previous-tick trail, when present.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sweep {
    pub before: Option<Trail>,
    pub now: Blade,
    pub length: f32,
}

impl Sweep {
    /// Converts this sweep's current blade position into a [`Trail`] at `now_ms`.
    #[inline]
    pub fn trail(&self, now_ms: u64) -> Trail {
        Trail {
            muzzle: self.now.muzzle,
            direction: self.now.direction,
            at_ms: now_ms,
        }
    }

    /// Returns the previous-tick muzzle and direction, or the current ones if absent.
    #[inline]
    pub fn start(&self) -> (Vec3, Vec3) {
        self.before
            .map_or((self.now.muzzle, self.now.direction), |t| {
                (t.muzzle, t.direction)
            })
    }
}

/// Returns `trail` if it is still fresh at `now_ms` under default rules.
#[inline]
pub fn fresh(trail: Option<Trail>, now_ms: u64) -> Option<Trail> {
    fresh_with_rules(trail, now_ms, &::rules::DEFAULTS)
}

/// [`fresh`] reading a live [`rules::RuleBook`].
#[inline]
pub fn fresh_with_rules(
    trail: Option<Trail>,
    now_ms: u64,
    book: &::rules::RuleBook,
) -> Option<Trail> {
    let trail_ms = book.sabers.blades.trail_ms;
    trail.filter(|t| now_ms.saturating_sub(t.at_ms) <= trail_ms)
}

/// Yields overlapping bounding boxes along `blade` for bolt clipping under default rules.
#[inline]
pub fn bolt_boxes(blade: &Blade) -> impl Iterator<Item = (Vec3, Vec3)> {
    bolt_boxes_with_rules(blade, &::rules::DEFAULTS)
}

/// [`bolt_boxes`] reading a live [`rules::RuleBook`].
#[inline]
pub fn bolt_boxes_with_rules(
    blade: &Blade,
    book: &::rules::RuleBook,
) -> impl Iterator<Item = (Vec3, Vec3)> {
    let reach = book.sabers.bolts.blade_reach;
    let along = math::sub(blade.tip, blade.muzzle);
    let pieces = (math::length(along) / reach).ceil().max(1.0) as usize;
    (0..=pieces).map(move |at| {
        let point = math::mad(blade.muzzle, at as f32 / pieces as f32, along);
        (point.map(|v| v - reach), point.map(|v| v + reach))
    })
}

/// Returns the unit vector from `a` to `b`, or `None` when both points coincide.
#[inline]
pub fn toward(a: Vec3, b: Vec3) -> Option<Vec3> {
    let mut d = math::sub(b, a);
    (math::normalize(&mut d) > 0.0).then_some(d)
}
