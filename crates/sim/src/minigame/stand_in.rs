//! A turret fight whose place a fight between ships has taken
//! (`vehicle_api::EncounterDef`).
//!
//! Nobody plays the turret fight then, and nothing of it is drawn. The scripts of the
//! module still count its enemies, and the last one to die starts the next part of the
//! story. So each enemy of the turret fight dies here when enough ships are out of action.

use sim_core::SimId;

use super::{Course, Hook, Raised, Rules};
use crate::wire::{DecodeError, Reader, Writer};

/// How a fight between ships goes on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShipFight {
    /// How long it has gone on, in milliseconds.
    pub time_ms: u64,
    /// The ship of the players. There is none before the first tick.
    pub ship: Option<SimId>,
    /// The hit points of the player and of each enemy in the turret fight, as the scripts
    /// see them. Who is dead has none.
    pub hit_points: Vec<Option<i32>>,
}

/// How the ships stand at the end of a tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Score {
    /// How many enemies are out of action.
    pub down: usize,
    /// How many enemies there are in all, with those who come later.
    pub enemies: usize,
    /// The ship of the players is out of action.
    pub is_lost: bool,
}

impl ShipFight {
    /// The fight at its beginning, in the place of the turret fight `rules`.
    pub fn new(rules: &Rules) -> Self {
        let mut fight = Self::default();
        fight.keep(&Course::new(rules));
        fight
    }

    /// The turret fight as the scripts of the module see it.
    pub fn course(&self, rules: &Rules) -> Course {
        let mut course = Course::new(rules);
        course.time_ms = self.time_ms;
        course.started = self.time_ms > 0;
        for (mover, points) in course.movers.iter_mut().zip(&self.hit_points) {
            mover.hp = points.unwrap_or(0);
            mover.alive = points.is_some();
        }
        course
    }

    /// Takes over what the scripts changed in `course`.
    pub fn keep(&mut self, course: &Course) {
        self.hit_points = (course.movers.iter())
            .map(|mover| mover.alive.then_some(mover.hp))
            .collect();
    }

    /// Whether the player's ship was out of action before the enemies were.
    pub fn is_lost(&self) -> bool {
        self.hit_points
            .first()
            .is_some_and(|points| points.unwrap_or(0) <= 0)
    }

    /// Goes on for `msec`. Returns the scripts of the module that run now: `OnCreate` for
    /// everybody at the beginning, `OnHeartbeat` for everybody who is alive, `OnDeath` for
    /// the enemies who die, and `OnDamage` and `OnDeath` for the player whose ship is out
    /// of action.
    pub fn step(&mut self, rules: &Rules, msec: u32, score: Score) -> Vec<Raised> {
        let mut course = self.course(rules);
        let mut raised = Vec::new();
        let enemies = rules.enemies.len();
        if !course.started {
            for n in 0..rules.followers() + rules.obstacles.len() {
                Course::raise(rules, &mut raised, Hook::Create, n, 0);
            }
        }
        course.time_ms += u64::from(msec);
        let has_points = |points: &Option<i32>| points.unwrap_or(0) > 0;
        let is_won = enemies > 0 && !self.hit_points.iter().skip(1).any(has_points);
        if score.is_lost && !is_won && !self.is_lost() {
            course.movers[0].hp = 0;
            course.damage(rules, 0, 0, &mut raised);
            course.died(rules, 0, 0, &mut raised);
        } else if !self.is_lost() {
            // The last enemy of the turret fight dies with the last ship.
            let dead = score.down.min(score.enemies) * enemies / score.enemies.max(1);
            for n in 1..=dead {
                let mover = &mut course.movers[n];
                if mover.alive && mover.hp > 0 {
                    mover.hp = 0;
                    course.died(rules, n, 0, &mut raised);
                }
            }
        }
        for n in 0..rules.followers() {
            if course.movers[n].alive {
                Course::raise(rules, &mut raised, Hook::Heartbeat, n, 0);
            }
        }
        self.time_ms = course.time_ms;
        self.keep(&course);
        raised
    }

    pub(crate) fn encode(&self, out: &mut Writer) {
        out.u64(self.time_ms);
        out.u32(self.ship.unwrap_or(SimId(0)).0);
        out.u32(self.hit_points.len() as u32);
        for points in &self.hit_points {
            out.u8(u8::from(points.is_some()));
            out.u32(points.unwrap_or(0) as u32);
        }
    }

    pub(crate) fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let time_ms = input.u64()?;
        let ship = Some(SimId(input.u32()?)).filter(|ship| ship.0 != 0);
        let count = input.u32()?;
        let hit_points = (0..count)
            .map(|_| {
                let is_alive = input.u8()? != 0;
                let points = input.u32()? as i32;
                Ok(is_alive.then_some(points))
            })
            .collect::<Result<_, DecodeError>>()?;
        Ok(Self {
            time_ms,
            ship,
            hit_points,
        })
    }
}
