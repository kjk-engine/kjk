//! What people remember of the players, once the fright is over: they go on
//! with what they do, but now and then one of them gives a player who comes
//! by a look, or a remark on what they did.

use sim_core::rng::hashed;

use crate::plugin::Day;
use crate::react::CALM;
use crate::state::{Deed, Doing};
use crate::view::{Body, Order, Who};

impl Deed {
    /// What the area's file calls the remarks on it (`Resident::remarks`).
    fn named(self) -> Option<&'static str> {
        match self {
            Deed::None => None,
            Deed::Menaced => Some("menaced"),
            Deed::Struck => Some("struck"),
            Deed::Fought => Some("fought"),
            Deed::Killed => Some("killed"),
        }
    }
}

impl Day<'_> {
    /// Notes what `doer` has done. The worst of it is what people remember.
    pub fn notes_deed(&mut self, deed: Deed, doer: u32) {
        /// For how long (ms), and how long after the last note of the same
        /// the next one is made.
        const REMEMBERS: u64 = 480_000;
        const NOTES: u64 = 1_000;
        let (now, trouble) = (self.now, &mut self.trouble);
        let forgotten = now >= trouble.recalls;
        if !forgotten && deed <= trouble.deed && now + REMEMBERS < trouble.recalls + NOTES {
            return;
        }
        if forgotten || deed >= trouble.deed {
            (trouble.deed, trouble.doer) = (deed, doer);
        }
        trouble.recalls = now + REMEMBERS;
    }

    /// Whether people still remember what `body` has done.
    fn is_known(&self, body: &Body) -> bool {
        self.trouble.deed != Deed::None
            && self.trouble.doer == body.id
            && self.now < self.trouble.recalls
    }

    /// Whom of the players `actor` has in mind and gives a look now, while
    /// they do nothing: `looks` is a number in [0, 1) that is another every few
    /// seconds.
    pub fn has_in_mind(&self, actor: usize, looks: f32) -> Option<u32> {
        /// Farther round (degrees) than this one would have to turn.
        const ROUND: f32 = 100.0;
        /// How often one looks.
        const OFTEN: f32 = 0.33;
        /// How near (metres) somebody is whom one was afraid of a moment ago,
        /// who has a weapon in the hand, and who has done something.
        const FEARED: f32 = 9.0;
        const ARMED: f32 = 6.0;
        const KNOWN: f32 = 4.2;
        /// How long (ms) one looks at whom one speaks to.
        const SPEAKS: u64 = 3_500;
        let (body, person) = (self.body(actor), &self.actors[actor].person);
        let speaks = person.said != 0 && self.now < person.said + SPEAKS;
        let near = |other: &&Body| {
            let (away, yaw) = body.way(other.at);
            let feared = person.of == other.id && person.fear(self.now) > 0.0;
            let minds = away < FEARED && feared
                || away < ARMED && other.armed
                || away < KNOWN && self.is_known(other);
            other.leads
                && other.alive
                && (minds || speaks && away < FEARED)
                && body.off(yaw).abs() < ROUND
                && self.sees(body, other)
        };
        (self.bodies.iter())
            .filter(|_| speaks || looks < OFTEN)
            .find(near)
            .map(|other| other.id)
    }

    /// Now and then somebody at ease has a word for a player who comes by: on
    /// what they have done, or on the weapon in their hand. Nobody leaves what
    /// they do for that.
    pub fn remarks(&mut self, actor: usize) {
        /// How near (metres) the player is, and how far round (degrees).
        const NEAR: f32 = 3.2;
        const ROUND: f32 = 95.0;
        /// How long (seconds) nobody else has one after it, at least and at
        /// most, and how long (ms) this one has none.
        const REST: [f32; 2] = [35.0, 80.0];
        const AGAIN: u64 = 240_000;
        /// How often one has one, in each span (ms) of time.
        const OFTEN: f32 = 0.5;
        const SPAN: u64 = 9_000;
        let (now, trouble) = (self.now, &self.trouble);
        let (body, person) = (self.body(actor), &self.actors[actor].person);
        let at_ease = matches!(person.doing, Doing::Stand | Doing::Stay | Doing::Walk)
            && person.alarm == 0
            && person.fear(now) < CALM
            && !self.held;
        let [least, most] = REST;
        let rests = least + (most - least) * hashed(trouble.said, body.id, 201);
        let may = (trouble.said == 0 || now >= trouble.said + (rests * 1000.0) as u64)
            && (person.said == 0 || now >= person.said + AGAIN);
        if !at_ease || !may || hashed(now / SPAN, body.id, 202) > OFTEN {
            return;
        }
        let by = (self.bodies.iter()).find(|other| {
            let (away, yaw) = body.way(other.at);
            other.leads
                && other.alive
                && !other.dangerous()
                && away < NEAR
                && body.off(yaw).abs() < ROUND
                && (other.armed || self.is_known(other))
                && self.sees(body, other)
        });
        let on = by.and_then(|by| {
            let deed = trouble.deed.named().filter(|_| self.is_known(by));
            deed.or_else(|| by.armed.then_some("armed"))
        });
        if let Some(on) = on {
            self.says(actor, on);
        }
    }

    /// `actor` says one of its remarks on `what`, another than the one that
    /// was heard last. Whether it has any.
    pub fn says(&mut self, actor: usize, what: &str) -> bool {
        let area = self.area;
        let Who::Resident(at) = self.body(actor).who else {
            return false;
        };
        let lines = area.residents[at].remarks.get(what).map(Vec::as_slice);
        let last = self.trouble.line;
        let mut new = lines.unwrap_or(&[]).to_vec();
        if new.len() > 1 {
            new.retain(|line| *line != last);
        }
        let nth = (self.roll(actor, 203) * new.len() as f32) as usize;
        let Some(&line) = new.get(nth) else {
            return false;
        };
        let now = self.now;
        (self.trouble.said, self.trouble.line) = (now, line);
        self.person(actor).said = now;
        self.order(actor, Order::Say { line });
        // Those whose words nobody has recorded are heard in their own voice.
        self.voice(actor, "remark");
        true
    }
}
