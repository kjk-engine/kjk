//! The player's companions while the player stands still: they sit down or
//! lean somewhere near, or look around where they stand, and are ready again
//! as soon as the player goes on.

use crate::danger::round_from;
use crate::plugin::Day;
use crate::state::{Doing, NONE};
use crate::view::{Body, Order, Who, flat};

/// How long (seconds) the player has stood still before one of them settles
/// down.
const SETTLES: [f32; 2] = [3.0, 8.0];
/// How long they do something on the spot.
pub const LOOKS: [f32; 2] = [9.0, 21.0];
/// How often one of them walks about for a few steps before that.
const STROLLS: f32 = 0.55;
/// How far (metres) from the player a place may be that one of them goes to,
/// and how far off the way there may lead.
const NEAR: [f32; 2] = [4.2, 4.6];
/// How far from the player they are at ease. That is a little more than where
/// they begin to follow (`minds.tasks.follow_near`), so there is no distance at
/// which they do neither.
const FOLLOWS: f32 = 5.0;
/// Slower than this (metres a second) the player stands.
const STANDS: f32 = 0.3;

impl Day<'_> {
    /// Whether the companion `actor` may do as it likes. As soon as it may
    /// not, it lets go of what it did.
    pub fn at_ease(&mut self, actor: usize) -> bool {
        let body = self.body(actor).clone();
        let leader = self.leader_of(&body);
        let stands = leader.is_some_and(|leader| {
            let [x, y] = leader.speed;
            flat(x, y) < STANDS && !leader.fights && !leader.armed
        });
        let free = !(self.held || body.taken || body.fights || body.armed);
        if free && stands && leader.is_some_and(|leader| body.way(leader.at).0 < FOLLOWS) {
            return true;
        }
        let person = self.actors[actor].person;
        match person.doing {
            // Between a table and a stool it finds no way to follow anybody.
            Doing::Stand if free && let Some(to) = self.first_steps(actor) => {
                self.order(
                    actor,
                    Order::Step {
                        to,
                        leaves: true,
                        anew: true,
                        runs: true,
                    },
                );
            }
            Doing::Stand => {
                let until = self.now + self.some_ms(actor, 111, SETTLES);
                self.person(actor).until = until;
            }
            // It gets up, unless it is wanted at once.
            Doing::Stay if free => self.get_up(actor),
            Doing::Leave if free && self.now < person.until => {
                self.handles(actor);
                self.finishes(actor);
            }
            _ => {
                self.halt(actor);
                self.lets_go(actor);
                self.person(actor).leaves();
                self.stand(actor, SETTLES);
            }
        }
        false
    }

    /// It ends what it did, though it follows somebody already: a walk would
    /// break the clip off and carry it away.
    fn finishes(&mut self, actor: usize) {
        let person = self.actors[actor].person;
        let (at, yaw) = (self.body(actor).at, self.body(actor).yaw);
        if let Some(clip) = self.book.played_by(person.clip) {
            self.order(actor, Order::play(clip, person.began));
        }
        self.order(actor, Order::Hold { at, yaw });
    }

    /// The player it goes with: the nearest one.
    fn leader_of(&self, body: &Body) -> Option<&Body> {
        (self.bodies.iter())
            .filter(|other| other.leads)
            .min_by(|a, b| body.way(a.at).0.total_cmp(&body.way(b.at).0))
    }

    /// Whether a companion is within `far` metres of its leader at each of
    /// `points`. The others may go anywhere.
    fn beside_leader(&self, actor: usize, points: &[[f32; 3]], far: f32) -> bool {
        let body = self.body(actor);
        body.who != Who::Companion
            || (self.leader_of(body))
                .is_some_and(|leader| points.iter().all(|&point| leader.way(point).0 < far))
    }

    /// Whether `actor` may go to `point`.
    pub fn within_reach(&self, actor: usize, point: [f32; 3]) -> bool {
        self.beside_leader(actor, &[point], NEAR[0])
    }

    /// Whether `actor` may take the way to `to`.
    pub fn stays_near(&self, actor: usize, to: [f32; 3]) -> bool {
        self.body(actor).who != Who::Companion
            || self.beside_leader(actor, &self.way_of(actor, to), NEAR[1])
    }

    /// Whether `actor` is a companion who has no place of its own just now.
    pub fn is_on_the_spot(&self, actor: usize) -> bool {
        self.body(actor).who == Who::Companion && self.actors[actor].person.place == NONE
    }

    /// Where the companion `actor` strolls to: a point near the player where
    /// it is in nobody's way, with the way it looks there, which is away from
    /// the player.
    fn strolls_to(&self, actor: usize) -> Option<([f32; 3], f32)> {
        /// How far (metres) from the player that is, and how far it goes at
        /// least.
        const OFF: [f32; 3] = [3.6, 2.9, 2.2];
        const LEAST: f32 = 1.6;
        /// How far (metres) it looks from there at least, past everything
        /// that is as high as this from the floor.
        const VIEW: f32 = 3.0;
        const HIGH: [f32; 3] = [0.2, 0.9, 1.6];
        /// How much room (metres) there is to the next who stands there.
        const ROOM: f32 = 1.4;
        let body = self.body(actor);
        let leader = self.leader_of(body)?;
        let first = self.roll(actor, 114) * 360.0;
        let round = [0.0, 100.0, 200.0, 300.0, 40.0, 140.0, 240.0];
        round_from(leader.at_floor(), first, &OFF, &round)
            .map(|(point, off)| (point, first + off))
            .filter(|&(point, yaw)| {
                let view = round_from(point, yaw, &[VIEW], &[0.0]).next();
                view.is_some_and(|(far, _)| self.free_between(point, far, HIGH))
            })
            .find(|&(point, _)| {
                body.way(point).0 > LEAST
                    && self.on_ways(point)
                    && self.straight(body.at_floor(), point)
                    && self.has_room(actor, point, ROOM)
                    && self.leaves_a_way(point)
                    && self.way_open(actor, point)
            })
    }

    /// It does something where it stands, or a few steps farther, and not
    /// what another companion does there already.
    pub fn on_the_spot(&mut self, actor: usize) {
        let others: Vec<u8> = (self.actors.iter().enumerate())
            .filter(|&(other, _)| other != actor && self.body(other).who == Who::Companion)
            .filter(|(_, them)| them.person.doing == Doing::Stay && them.person.place == NONE)
            .map(|(_, them)| them.person.does)
            .collect();
        let mut choices: Vec<u8> = (0..self.area.companions.len() as u8)
            .filter(|does| !others.contains(does))
            .collect();
        if choices.is_empty() {
            return self.stand(actor, SETTLES);
        }
        let which = (self.roll(actor, 112) * choices.len() as f32) as usize;
        let last = choices.len() - 1;
        self.person(actor).does = choices.swap_remove(which.min(last));
        let strolls = self.roll(actor, 113) < STROLLS;
        let Some((to, yaw)) = self.strolls_to(actor).filter(|_| strolls) else {
            return self.begin_stay(actor);
        };
        let now = self.now;
        let person = self.person(actor);
        person.yaw = yaw;
        person.begin(Doing::Walk, now, 12_000);
        self.rest(actor);
        self.heads_for(actor, to);
    }
}
