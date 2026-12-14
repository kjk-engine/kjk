//! Real-time server skeleton pose following and lock freezing (`combat.sabers`).
//!
//! Shared [`Posed`], [`Shown`], and [`Posed::pose`] remain in
//! [`sim_world::saber::blades`] because `game` reads them.

use sim_world::motion::{Anim, AnimTable, MotionState};
use sim_world::saber::blades::{Posed, Shown};
use sim_world::skeleton::{Playback, Played, Sequence, StanceSets, Wield, sequence, stance};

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

/// Real-time pose playback helpers on [`Posed`].
pub trait PosedActionExt {
    fn follow(
        &mut self,
        ps: &MotionState,
        torso_speed: f32,
        anims: &AnimTable,
        stance: Option<Stance<'_>>,
        now: u64,
    );
    fn follow_with_rules(
        &mut self,
        ps: &MotionState,
        torso_speed: f32,
        anims: &AnimTable,
        stance: Option<Stance<'_>>,
        now: u64,
        book: &rules::RuleBook,
    );
    fn freeze(&mut self, anim: Anim, frame: i32, anims: &AnimTable, now: u64);
    fn freeze_with_rules(
        &mut self,
        anim: Anim,
        frame: i32,
        anims: &AnimTable,
        now: u64,
        book: &rules::RuleBook,
    );
}

impl PosedActionExt for Posed {
    fn follow(
        &mut self,
        ps: &MotionState,
        torso_speed: f32,
        anims: &AnimTable,
        stance: Option<Stance>,
        now: u64,
    ) {
        self.follow_with_rules(ps, torso_speed, anims, stance, now, &rules::DEFAULTS);
    }

    fn follow_with_rules(
        &mut self,
        ps: &MotionState,
        torso_speed: f32,
        anims: &AnimTable,
        stance: Option<Stance>,
        now: u64,
        book: &rules::RuleBook,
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
                None => (speed * sim_world::motion::clip_speed(anim), blend_ms),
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

    fn freeze(&mut self, anim: Anim, frame: i32, anims: &AnimTable, now: u64) {
        self.freeze_with_rules(anim, frame, anims, now, &rules::DEFAULTS);
    }

    fn freeze_with_rules(
        &mut self,
        anim: Anim,
        frame: i32,
        anims: &AnimTable,
        now: u64,
        book: &rules::RuleBook,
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

}
