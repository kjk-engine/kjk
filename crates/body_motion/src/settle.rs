//! All corrections of one body, in their order.

use crate::arms::{Arms, Elbows, Follow};
use crate::clench::clench;
use crate::feet::{Feet, Ground};
use crate::figure::Side;
use crate::hold::{Hold, Holding};
use crate::lay::Lay;
use crate::physique::Physique;
use crate::pose::{Joint, Pose, eased};
use crate::roll::Rolls;
use crate::second::{Second, Takes, out_of};

/// How fast a weapon goes to where it hits (seconds, `Hands::hits`).
const HITS_S: f32 = 0.05;

/// What a body has in its hands.
#[derive(Debug, Clone, Copy, Default)]
pub struct Hands<'a> {
    pub left: Option<Holding<'a>>,
    pub right: Option<Holding<'a>>,
    /// How the left hand takes the right hand's weapon. `None` where it never
    /// does.
    pub second: Option<Takes<'a>>,
    /// How much the pose was made for this body's own arms (0 to 1), as Jedi
    /// Academy's poses are. KOTOR's clips were made for other arms.
    pub own: f32,
    /// The body is seen through its own eyes. Its arms are where the view
    /// wants them, and nothing pushes them out of the body.
    pub eyes: bool,
    /// The weapons are where they hit: they stay where the pose had them
    /// before `Settle::stand`, whatever moves the body after that.
    pub hits: bool,
}

/// What the pose is laid on.
#[derive(Debug, Clone, Copy)]
pub struct Stand {
    /// Seconds since the last pose.
    pub step: f32,
    pub ground: Ground,
    /// How much the body is on the ground (0 to 1).
    pub share: f32,
    /// How much the pose was made for this body's own legs (0 to 1), as
    /// `Hands::own`.
    pub own: f32,
}

/// One of the corrections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Feet,
    Hold,
    Arms,
    Second,
    Elbows,
    Rolls,
}

impl Step {
    pub const ALL: [Step; 6] = [
        Step::Feet,
        Step::Hold,
        Step::Arms,
        Step::Second,
        Step::Elbows,
        Step::Rolls,
    ];
}

/// The corrections of one body, from pose to pose. A body that jumps to
/// another place or another clip without a blend starts with a new one.
#[derive(Debug, Clone, Default)]
pub struct Settle {
    /// Whether it has seen a pose.
    begun: bool,
    /// How much the body is on the floor that `stand` knows (0 to 1).
    bears: f32,
    /// Where each hand had its weapon before `stand`, and how much that place
    /// counts (0 to 1, `Hands::hits`).
    before: Option<[Joint; 2]>,
    hits: f32,
    /// Which hands had nothing in them in the last `hands`.
    free: [bool; 2],
    lay: Lay,
    feet: Feet,
    holds: [Hold; 2],
    arms: Arms,
    second: Second,
    follow: Follow,
    elbows: Elbows,
    rolls: Rolls,
    /// Corrections that are left out, to find which one does something.
    without: [bool; Step::ALL.len()],
}

impl Settle {
    /// Leaves some corrections out, to find which one does something.
    pub fn without(steps: &[Step]) -> Settle {
        Settle {
            without: Step::ALL.map(|step| steps.contains(&step)),
            ..Settle::default()
        }
    }

    fn does(&self, step: Step) -> bool {
        !self.without[step as usize]
    }

    pub fn settle(&mut self, physique: &Physique, pose: &mut Pose, stand: Stand, hands: Hands) {
        self.free = [hands.left, hands.right].map(|holding| holding.is_none());
        self.stand(physique, pose, stand);
        self.hands(physique, pose, stand.step, hands);
        if let Some(drive) = &physique.drive {
            drive.drive(pose);
        }
    }

    /// The feet alone. The game lays them on slopes and steps after this.
    pub fn stand(&mut self, physique: &Physique, pose: &mut Pose, stand: Stand) {
        self.bears = stand.share.clamp(0.0, 1.0);
        self.notes(physique, pose);
        if self.does(Step::Feet) {
            let free = (self.free, self.bears);
            self.lay.settle(physique, pose, stand.step, free);
            self.feet.settle(physique, pose, stand);
        }
    }

    /// Its feet are not on the ground that `stand` knows. They start anew when
    /// they come back to it.
    pub fn lift(&mut self, physique: &Physique, pose: &Pose) {
        self.feet = Feet::default();
        self.lay.lift();
        self.bears = 0.0;
        self.notes(physique, pose);
    }

    /// Keeps where the weapons are. What turns the body before `hands`, as
    /// the feet, a slope or a blow do, does not move a weapon that hits.
    fn notes(&mut self, physique: &Physique, pose: &Pose) {
        self.before = Some([0, 1].map(|i| pose.global[physique.arms[i].weapon]));
    }

    /// The hands and the arms, `step` seconds after the last pose.
    pub fn hands(&mut self, physique: &Physique, pose: &mut Pose, step: f32, hands: Hands) {
        self.free = [hands.left, hands.right].map(|holding| holding.is_none());
        let near = physique.near(pose, hands.own);
        self.follow.clip(physique, pose);
        let holds = self.does(Step::Hold);
        for (arm, holding) in physique.arms.iter().zip([hands.left, hands.right]) {
            if holds && holding.is_none() {
                clench(physique, arm, pose);
            }
        }
        let hits = if hands.hits { 1.0 } else { 0.0 };
        self.hits += (hits - self.hits) * if self.begun { eased(step, HITS_S) } else { 1.0 };
        for (i, holding) in [hands.left, hands.right].into_iter().enumerate() {
            let hold = &mut self.holds[i];
            match holding.filter(|_| holds) {
                Some(holding) => {
                    if !self.begun {
                        *hold = Hold::held();
                    }
                    let back = self.before.map(|before| (before[i], self.hits));
                    let pistol = matches!(hands.second, Some(Takes::Cup(_)));
                    hold.settle(physique, pose, (holding, hands.own, back), (step, pistol));
                }
                None => hold.let_go(&physique.arms[i], pose, step),
            }
        }
        self.before = None;
        self.begun = true;
        let held = self.second.holding();
        if hands.eyes || !self.does(Step::Arms) {
            self.arms = Arms::default();
        } else {
            self.arms
                .settle(physique, pose, step, ([held, false], self.bears));
        }
        // The right arm first, because the left hand may hold its weapon.
        self.follow
            .settle(physique, pose, Side::Right, (false, step));
        self.tether(physique, pose, (Side::Right, hands.right));
        match (
            hands.second.filter(|_| self.does(Step::Second)),
            hands.right,
            hands.left,
        ) {
            (Some(takes), Some(right), None) => {
                self.second
                    .settle(physique, pose, (takes, right.weapon, near), step);
            }
            _ => self.second.let_go(),
        }
        // The extra speed for a swinging two-handed weapon would let the
        // forearm snap round when the shooting hand jerks back.
        let firm = self.second.firm() && !matches!(hands.second, Some(Takes::Cup(_)));
        let late = self.follow.settle(physique, pose, Side::Left, (firm, step));
        self.tether(physique, pose, (Side::Left, hands.left));
        // A free hand beside the other hand's weapon stays out of it too.
        if let (Some(right), None) = (hands.right, hands.left)
            && self.does(Step::Second)
            && (late || !self.second.holding())
        {
            match hands.second {
                Some(Takes::Cup(cup)) if !self.second.holding() => {
                    cup.pass(physique, pose, right.weapon, near)
                }
                Some(Takes::Cup(cup)) => out_of(physique, pose, &cup.field),
                Some(Takes::Hilt(_)) if self.second.firm() => {
                    self.second.behind(physique, pose, right.weapon)
                }
                _ => out_of(physique, pose, right.weapon),
            }
        }
        if hands.eyes || !self.does(Step::Elbows) {
            self.elbows = Elbows::default();
        } else {
            self.elbows
                .settle(physique, pose, (step, self.follow.went()), self.bears);
        }
        if self.does(Step::Rolls) {
            self.rolls.settle(&physique.elbows, pose, step);
        }
    }

    /// Keeps a weapon that hits near to where it does.
    fn tether(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (side, holding): (Side, Option<Holding>),
    ) {
        let i = side.index();
        if holding.is_some_and(|h| !h.grasp.gun)
            && self.holds[i].tether(&physique.arms[i], pose, self.hits)
        {
            self.follow.drawn(physique, pose, side);
        }
    }

    pub fn feet(&self) -> &Feet {
        &self.feet
    }

    /// Whether the left hand holds the right hand's weapon.
    pub fn second(&self) -> bool {
        self.second.holding()
    }
}

/// The side that a weapon node belongs to.
pub fn side_of(weapon_node: &str) -> Option<Side> {
    match weapon_node.to_ascii_lowercase().as_str() {
        "lhand" => Some(Side::Left),
        "rhand" => Some(Side::Right),
        _ => None,
    }
}
