//! This crate as the game sees it (`body_fit`).

use std::sync::Arc;

use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use body_fit::{Floor, Joint, Weapon, Wound};
use glam::Vec3;

use crate::drive::Drive;
use crate::feet::{self, Ground};
use crate::kit::{self, Grips, Kit};
use crate::physique::is_new;
use crate::pose::{Pose, Skeleton};
use crate::settle::{Hands, Settle, Stand};

/// What a program hands to `body_fit::install`.
pub static BODIES: Bodies = Bodies;

pub struct Bodies;

impl body_fit::Bodies for Bodies {
    fn knows(&self, ir: &ModelIr) -> bool {
        is_new(ir)
    }

    fn body(
        &self,
        ir: &ModelIr,
        ready: &dyn Fn(u8) -> Option<Arc<AnimationIr>>,
    ) -> Option<Arc<dyn body_fit::Body>> {
        Some(Arc::new(Body(Kit::new(ir, ready)?)))
    }

    fn bones(&self, ir: &ModelIr) -> Option<Arc<dyn body_fit::Bones>> {
        let skeleton = Skeleton::of(ir);
        let drive = Drive::of(&skeleton)?;
        Some(Arc::new(Bones { skeleton, drive }))
    }
}

struct Body(Kit);

impl body_fit::Body for Body {
    fn rest(&self) -> &[Joint] {
        &self.0.physique.skeleton.rest
    }

    fn runs_under(&self, poses: &[Vec<Joint>], step: f32) -> Vec3 {
        feet::runs_under(&self.0.physique, poses, step)
    }

    fn grips(
        &self,
        wield: u8,
        weapons: [Option<Weapon>; 2],
        soon: &dyn Fn(body_fit::Grips),
    ) -> body_fit::Grips {
        let weapons = weapons.map(|w| w.map(|w| Arc::new(kit::Weapon::new(&w.triangles, w.gun))));
        let own = self.0.own(wield, weapons);
        soon(Arc::new(own.clone()));
        Arc::new(self.0.second(wield, own))
    }

    fn starts(self: Arc<Self>) -> Box<dyn body_fit::Fitting> {
        Box::new(Fitting {
            body: self,
            settle: Settle::default(),
        })
    }
}

struct Fitting {
    body: Arc<Body>,
    settle: Settle,
}

/// Runs `work` on the pose that `local` is.
fn posed(skeleton: &Skeleton, local: &mut Vec<Joint>, work: impl FnOnce(&mut Pose)) {
    let mut pose = Pose::new(skeleton, std::mem::take(local));
    work(&mut pose);
    *local = pose.local;
}

impl body_fit::Fitting for Fitting {
    fn stand(&mut self, local: &mut Vec<Joint>, floor: Floor) {
        let physique = &self.body.0.physique;
        let Floor {
            step,
            moved,
            share,
            own,
            soles,
        } = floor;
        let stand = Stand {
            step,
            ground: Ground { moved },
            share,
            own,
            soles,
        };
        posed(&physique.skeleton, local, |pose| {
            self.settle.stand(physique, pose, stand)
        });
    }

    fn lift(&mut self, local: &mut Vec<Joint>) {
        let physique = &self.body.0.physique;
        posed(&physique.skeleton, local, |pose| {
            self.settle.lift(physique, pose)
        });
    }

    fn marks(&mut self, local: &mut Vec<Joint>) {
        let physique = &self.body.0.physique;
        posed(&physique.skeleton, local, |pose| {
            self.settle.marks(physique, pose)
        });
    }

    fn hands(
        &mut self,
        local: &mut Vec<Joint>,
        step: f32,
        grips: Option<&body_fit::Grips>,
        how: body_fit::Manner,
    ) {
        let body_fit::Manner {
            own,
            eyes,
            hits,
            second,
            fingers,
        } = how;
        let physique = &self.body.0.physique;
        let held = grips.and_then(|g| g.downcast_ref::<Grips>());
        let hands = Hands {
            own,
            eyes,
            hits,
            both: second,
            fingers,
            ..held.map_or(Hands::default(), |g| g.hands(own))
        };
        posed(&physique.skeleton, local, |pose| {
            self.settle.hands(physique, pose, step, hands)
        });
    }

    fn second(&self) -> bool {
        self.settle.second()
    }

    fn planted(&self) -> [f32; 2] {
        self.settle.feet().planted()
    }
}

struct Bones {
    skeleton: Skeleton,
    drive: Drive,
}

impl body_fit::Bones for Bones {
    fn rest(&self) -> &[Joint] {
        &self.skeleton.rest
    }

    fn drive(&self, local: &mut Vec<Joint>, wound: &mut Wound) {
        posed(&self.skeleton, local, |pose| {
            self.drive.drive_on(pose, wound)
        });
    }
}
