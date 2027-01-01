//! All corrections of one body, in their order.

use body_fit::Wound;
use glam::Vec3;

use crate::apart::Apart;
use crate::arms::{Arms, Elbows, Follow};
use crate::astray::Astray;
use crate::beside::Beside;
use crate::clear::{Clear, HITS};
use crate::clench::{Fingers, bare};
use crate::feet::{Feet, Ground};
use crate::figure::Side;
use crate::folded::Folded;
use crate::hold::{Hold, Holding, RELIEF, relieve};
use crate::lay::Lay;
use crate::original::Near;
use crate::physique::Physique;
use crate::pose::{Joint, Pose, eased};
use crate::quiet::Quiet;
use crate::roll::Roll;
use crate::second::{Past, Second, Takes};

/// How fast a weapon goes to where it hits (seconds, `Hands::hits`).
const HITS_S: f32 = 0.05;
/// The same as `RELIEF` for a left hand that holds the right one's weapon. The
/// weapon stays where it is.
const SECOND: (f32, f32) = (1.29, 0.48);
/// How often the first pose is settled before it is shown, and how far apart
/// (seconds).
const RESTS: (usize, f32) = (4, 1.0 / 30.0);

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
    /// How much the body that the pose was made for has its left hand on the
    /// right hand's hilt (0 to 1). `None` where that is not known.
    pub both: Option<f32>,
    /// How far the fingers of that body bend. Hands that hold nothing follow
    /// them. `None` where that is not known.
    pub fingers: Option<Fingers>,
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
    /// The soles of the body that such a pose comes from.
    pub soles: Option<[[Vec3; 8]; 2]>,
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
    /// Whether it has seen a pose, and whether that was the first one, which is
    /// settled several times.
    begun: bool,
    rests: bool,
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
    /// The left arm on its way off the right hand's weapon.
    leaves: Arms,
    clear: [Clear; 2],
    apart: Apart,
    beside: Beside,
    astray: [Astray; 2],
    folded: Folded,
    second: Second,
    /// How far the free left hand is moved out of the right hand's weapon.
    past: Past,
    follow: Follow,
    quiet: Quiet,
    elbows: Elbows,
    rolls: [Roll; 2],
    /// The twist of the arms of the last pose.
    wound: Wound,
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
            drive.drive_on(pose, &mut self.wound);
        }
    }

    /// The same for a body that the clips of a staged cutscene put on its
    /// marks.
    pub fn staged(&mut self, physique: &Physique, pose: &mut Pose, step: f32, hands: Hands) {
        self.marks(physique, pose);
        self.hands(physique, pose, step, hands);
        if let Some(drive) = &physique.drive {
            drive.drive_on(pose, &mut self.wound);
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

    /// The feet of an actor on the marks of a staged cutscene go where
    /// KOTOR's own body has them. In the place of `stand`.
    pub fn marks(&mut self, physique: &Physique, pose: &mut Pose) {
        self.lift(physique, pose);
        if self.does(Step::Feet) {
            crate::marks::follow(physique, pose);
        }
    }

    /// Keeps where the weapons are. What turns the body before `hands`, as
    /// the feet, a slope or a blow do, does not move a weapon that hits.
    fn notes(&mut self, physique: &Physique, pose: &Pose) {
        self.before = Some([0, 1].map(|i| pose.global[physique.arms[i].weapon]));
    }

    /// The hands and the arms, `step` seconds after the last pose.
    pub fn hands(&mut self, physique: &Physique, pose: &mut Pose, step: f32, hands: Hands) {
        if !self.begun {
            // Nothing came before this pose, so everything comes to rest in it.
            let (start, before) = (pose.clone(), self.before);
            self.rests = true;
            for _ in 0..RESTS.0 {
                self.take_hold(physique, pose, RESTS.1, hands);
                pose.clone_from(&start);
                self.before = before;
                self.second.waits();
            }
        }
        self.take_hold(physique, pose, step, hands);
        self.rests = false;
    }

    fn take_hold(&mut self, physique: &Physique, pose: &mut Pose, step: f32, hands: Hands) {
        self.free = [hands.left, hands.right].map(|holding| holding.is_none());
        let near = Near {
            both: hands.both.filter(|_| hands.own > 0.5),
            ..physique.near(pose, hands.own)
        };
        self.follow.clip(physique, pose);
        self.quiet.clip(physique, pose, (step, self.rests));
        let holds = self.does(Step::Hold);
        for (i, holding) in [hands.left, hands.right].into_iter().enumerate() {
            if holds && holding.is_none() {
                let arm = &physique.arms[i];
                let other = hands.fingers.map(|fingers| (fingers[i], hands.own));
                bare(physique, arm, pose, other);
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
        // The right arm first, because the left hand may hold its weapon or
        // lie against it.
        self.out_of_body(physique, pose, (Side::Right, false), (step, hands.eyes));
        self.clear(
            physique,
            pose,
            (Side::Right, hands.right),
            (step, hands.eyes),
        );
        let grips = (Side::Right, hands.right.is_some());
        self.aside(physique, pose, grips, (step, hands.eyes));
        self.relieve(physique, pose, (Side::Right, hands.right), hands.eyes);
        (self.follow).hold(physique, pose, (Side::Right, false), step);
        self.follow.drawn(physique, pose, Side::Right);
        self.tether(physique, pose, (Side::Right, hands.right), step);
        let held = (Side::Left, self.second.holding());
        self.out_of_body(physique, pose, held, (step, hands.eyes));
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
        // A hand that has let go of the weapon goes round the body.
        let leaves = !self.second.holding() && self.second.ahead().is_some();
        if leaves && !hands.eyes && self.does(Step::Arms) {
            let how = (Side::Left, false, 0.0);
            let step = (step, self.quiet.arm(Side::Left));
            self.leaves.settle(physique, pose, step, how);
        } else {
            self.leaves = Arms::begun();
        }
        self.clear(physique, pose, (Side::Left, hands.left), (step, hands.eyes));
        // A hand that has hold of the other one's weapon has its place there.
        if hands.eyes || !self.does(Step::Arms) {
            self.apart = Apart::default();
        } else {
            let weapons = [hands.left, hands.right].map(|h| h.map(|h| h.weapon));
            let (firm, ahead) = (self.second.firm(), self.second.ahead());
            let pace = (step, self.quiet.both());
            (self.apart).settle(physique, pose, (weapons, firm, ahead), pace);
        }
        let grips = hands.left.is_some() || self.second.holding();
        self.aside(physique, pose, (Side::Left, grips), (step, hands.eyes));
        self.relieve(physique, pose, (Side::Left, hands.left), hands.eyes);
        let eased = self.second.holding()
            && !hands.eyes
            && self.does(Step::Elbows)
            && relieve(&physique.arms[Side::Left.index()], pose, SECOND);
        let left = (Side::Left, self.second.holding());
        let late = self.follow.hold(physique, pose, left, step);
        self.tether(physique, pose, (Side::Left, hands.left), step);
        // A free hand beside the other hand's weapon stays out of it too.
        if let (Some(right), None) = (hands.right, hands.left)
            && self.does(Step::Second)
            && (late || eased || self.apart.out() > 1e-3 || !self.second.holding())
        {
            // The weapon pushes a hand away faster than that moves by itself.
            let mut pushed = false;
            match hands.second {
                Some(Takes::Cup(cup)) if !self.second.holding() => {
                    cup.pass(physique, pose, right.weapon, near)
                }
                Some(takes @ Takes::Cup(cup)) if eased && self.second.firm() => {
                    self.second.behind(physique, pose, (takes, &cup.field))
                }
                Some(Takes::Cup(cup)) => self.past.settle(physique, pose, (&cup.field, true)),
                Some(takes) if self.second.firm() => {
                    self.second.behind(physique, pose, (takes, right.weapon));
                    pushed = true;
                }
                _ => {
                    let held = (right.weapon, right.grasp.gun);
                    self.past.settle(physique, pose, held);
                    pushed = true;
                }
            }
            if pushed {
                self.follow.pushed(physique, pose, step);
            } else {
                self.follow.hold(physique, pose, left, step);
            }
        }
        // Nor does one of its fingers go through that on the way.
        let passes = (hands.right)
            .filter(|_| hands.left.is_none() && self.does(Step::Second) && !self.second.firm());
        (self.beside).settle(physique, pose, passes.map(|right| right.weapon), step);
        let free = hands.left.is_none() && self.second.ahead().is_none();
        self.lies(physique, pose, (Side::Left, free), (step, hands.eyes));
        self.follow.drawn(physique, pose, Side::Left);
        // The left upper arm may have come nearer to a hand that lies on it.
        let empty = hands.left.is_none() && hands.right.is_none();
        let empty = empty && !hands.eyes && self.does(Step::Arms);
        let pace = (step, self.quiet.both());
        self.folded.settle(physique, pose, empty, pace);
        if empty {
            let speeds = [Side::Left, Side::Right].map(|side| self.quiet.arm(side));
            self.follow.rest(physique, pose, (step, speeds));
        }
        let free = (Side::Right, hands.right.is_none());
        self.lies(physique, pose, free, (step, hands.eyes));
    }

    /// The arm and the hand out of the body. A hand that is `held` stays.
    fn out_of_body(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (side, held): (Side, bool),
        (step, eyes): (f32, bool),
    ) {
        if eyes || !self.does(Step::Arms) {
            self.arms = Arms::default();
        } else {
            let how = (side, held, self.bears);
            let step = (step, self.quiet.arm(side));
            self.arms.settle(physique, pose, step, how);
        }
    }

    /// The fingers of a `free` hand out of the body.
    fn lies(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (side, free): (Side, bool),
        (step, eyes): (f32, bool),
    ) {
        let free = free && !eyes && self.does(Step::Arms);
        self.astray[side.index()].settle(physique, pose, (side, free), step);
    }

    /// The weapon of a hand out of the body.
    fn clear(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (side, holding): (Side, Option<Holding>),
        (step, eyes): (f32, bool),
    ) {
        let i = side.index();
        match holding.filter(|_| !eyes && self.does(Step::Arms)) {
            Some(holding) => {
                let held = (&physique.arms[i], holding.weapon, holding.grasp.gun);
                self.clear[i].settle(physique, pose, held, step);
            }
            None => self.clear[i] = Clear::default(),
        }
    }

    /// The elbow out of the body and the upper arm rolled, while the hand
    /// stays where it is.
    fn aside(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (side, grips): (Side, bool),
        (step, eyes): (f32, bool),
    ) {
        if eyes || !self.does(Step::Elbows) {
            self.elbows = Elbows::default();
        } else {
            let went = self.follow.went()[side.index()];
            let quiet = self.quiet.arm(side).quiet();
            let how = (step, went, quiet, self.bears);
            (self.elbows).settle(physique, pose, (side, grips), how);
        }
        if self.does(Step::Rolls)
            && let Some(elbow) = physique.elbows.get(side.index())
        {
            self.rolls[side.index()].settle(elbow, pose, step);
        }
    }

    /// A wrist that is still bent too far turns back with its weapon, if that
    /// hits nothing.
    fn relieve(
        &self,
        physique: &Physique,
        pose: &mut Pose,
        (side, holding): (Side, Option<Holding>),
        eyes: bool,
    ) {
        if holding.is_some() && !eyes && self.does(Step::Elbows) {
            let most = RELIEF.1 * (1.0 - self.hits);
            relieve(&physique.arms[side.index()], pose, (RELIEF.0, most));
        }
    }

    /// Keeps a weapon that hits near to where it does, and out of the heel of
    /// its hand.
    fn tether(
        &mut self,
        physique: &Physique,
        pose: &mut Pose,
        (side, holding): (Side, Option<Holding>),
        step: f32,
    ) {
        let i = side.index();
        if holding.is_some_and(|h| !h.grasp.gun)
            && self.holds[i].tether(&physique.arms[i], pose, (self.hits, self.out(side)))
        {
            self.follow.drawn(physique, pose, side);
        }
        if let Some(holding) = holding.filter(|_| self.does(Step::Hold)) {
            self.holds[i].spares(physique, pose, holding, step);
        }
    }

    /// How far a hand is out of its way to keep clear of the body and of the
    /// other hand (metres).
    fn out(&self, side: Side) -> f32 {
        let clear = self.clear[side.index()].out();
        match side {
            Side::Left => (clear + self.apart.out()).min(HITS),
            Side::Right => clear,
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
