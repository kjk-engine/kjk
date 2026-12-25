//! A clip as the authoring scripts write it (`tools/life_clips/motion.py`,
//! `Clip.export`): for every key time, where the hips, chest, head, feet and
//! hands of the author's body are. `solve` puts another body into the same
//! poses.

use glam::{Quat, Vec3};
use serde::Deserialize;

/// The author's body (`tools/life_clips/rig.py`), in metres: what a clip's
/// places were written for.
pub mod author {
    /// The ankle over the ground, the thigh and shin, and the arm to the
    /// wrist.
    pub const ANKLE: f32 = 0.104;
    pub const THIGH: f32 = 0.4;
    pub const SHIN: f32 = 0.4295;
    pub const ARM: f32 = 0.5471;
    pub const FOREARM: f32 = 0.273;
    /// From the hip joints down to a seat and back to a wall, and the hip
    /// joints' height when it stands.
    pub const SEAT: f32 = 0.095;
    pub const BACK: f32 = 0.135;
    pub const STAND: f32 = 0.932;
    /// The ball of the foot from the ankle: ahead, and over the sole.
    pub const BALL: f32 = 0.149;
    pub const SOLE: f32 = 0.015;
    /// From the head joint to the top of the head and to the tip of the nose.
    pub const CROWN: f32 = 0.185;
    pub const NOSE: f32 = 0.11;
}

/// Where a hand is held: `at` and `turn` in the space each frame names.
#[derive(Debug, Clone, Deserialize)]
pub struct Held {
    #[serde(rename = "in")]
    pub space: Vec<String>,
    at: Vec<f32>,
    turn: Vec<f32>,
}

/// A hand's way from one hold (`a`) to the next (`b`), `to_b` of the way.
#[derive(Debug, Clone, Deserialize)]
pub struct Hand {
    pub a: Held,
    pub b: Held,
    pub to_b: Vec<f32>,
    elbow: Vec<f32>,
    pub touch: Vec<u8>,
    pub curl: Vec<f32>,
    /// How far the index finger stays straight while the others bend.
    #[serde(default)]
    index: Vec<f32>,
    shrug: Vec<f32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Foot {
    at: Vec<f32>,
    turn: Vec<f32>,
    knee: Vec<f32>,
    /// 0 in the air, 1 on the ground, 2 against the wall behind.
    pub on: Vec<u8>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Kneel {
    pub side: Side,
    pub at: [f32; 3],
    pub on: Vec<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum Side {
    L,
    R,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::L, Side::R];

    /// -1 on the character's left, 1 on its right.
    pub fn sign(self) -> f32 {
        match self {
            Side::L => -1.0,
            Side::R => 1.0,
        }
    }

    pub fn letter(self) -> char {
        match self {
            Side::L => 'l',
            Side::R => 'r',
        }
    }

    pub fn other(self) -> Side {
        match self {
            Side::L => Side::R,
            Side::R => Side::L,
        }
    }
}

/// A thing in a hand, by the name the area's file gives its model.
#[derive(Debug, Clone, Deserialize)]
pub struct Thing {
    pub side: Side,
    pub thing: String,
}

fn blend() -> f32 {
    0.3
}

#[derive(Debug, Clone, Deserialize)]
pub struct Clip {
    pub name: String,
    pub loops: bool,
    pub length: f32,
    pub times: Vec<f32>,
    /// The height of what it sits on, and where (y) what it leans on is.
    pub seat: Option<f32>,
    pub wall: Option<f32>,
    /// How high the wall is, when it ends below the shoulders as a counter
    /// does.
    #[serde(default)]
    pub top: Option<f32>,
    /// Where (x) what its shoulder leans on is.
    #[serde(default)]
    pub side: Option<f32>,
    /// It moves the upper body alone, over the body's own walk.
    #[serde(default)]
    pub upper: bool,
    /// How long (seconds) what was played before goes over into it.
    #[serde(default = "blend")]
    pub blend: f32,
    /// How fast (degrees a second, to the left) the body turns meanwhile: its
    /// feet step round against that.
    #[serde(default)]
    pub turns: f32,
    #[serde(default)]
    pub events: Vec<(f32, String)>,
    /// What it has in its hands.
    #[serde(default)]
    pub holds: Vec<Thing>,
    #[serde(default)]
    pub kneel: Vec<Kneel>,
    hips: Vec<f32>,
    hips_turn: Vec<f32>,
    chest: Vec<f32>,
    head: Vec<f32>,
    /// How far the jaw is open, 0 to 1.
    #[serde(default)]
    pub jaw: Vec<f32>,
    #[serde(rename = "footL")]
    foot_l: Foot,
    #[serde(rename = "footR")]
    foot_r: Foot,
    #[serde(rename = "handL")]
    hand_l: Hand,
    #[serde(rename = "handR")]
    hand_r: Hand,
}

fn v3(from: &[f32], k: usize) -> Vec3 {
    from.get(k * 3..k * 3 + 3)
        .map_or(Vec3::ZERO, Vec3::from_slice)
}

fn turn(from: &[f32], k: usize) -> Quat {
    from.get(k * 4..k * 4 + 4)
        .map_or(Quat::IDENTITY, |q| Quat::from_slice(q).normalize())
}

impl Held {
    pub fn at(&self, k: usize) -> Vec3 {
        v3(&self.at, k)
    }
    pub fn turn(&self, k: usize) -> Quat {
        turn(&self.turn, k)
    }
}

impl Hand {
    /// How far each finger bends, the index first.
    pub fn bends(&self, k: usize) -> [f32; 4] {
        let curl = self.curl[k];
        let index = self.index.get(k).copied().unwrap_or(0.0);
        [curl * (1.0 - index), curl, curl, curl]
    }

    pub fn elbow(&self, k: usize) -> Vec3 {
        v3(&self.elbow, k)
    }
    /// How many degrees the shoulder is up and forward.
    pub fn shrug(&self, k: usize) -> [f32; 2] {
        [self.shrug[k * 2], self.shrug[k * 2 + 1]]
    }
}

impl Foot {
    pub fn at(&self, k: usize) -> Vec3 {
        v3(&self.at, k)
    }
    pub fn turn(&self, k: usize) -> Quat {
        turn(&self.turn, k)
    }
    /// The way the knee points.
    pub fn knee(&self, k: usize) -> Vec3 {
        v3(&self.knee, k)
    }
}

impl Clip {
    pub fn read(json: &str) -> Result<Clip, String> {
        let clip: Clip = serde_json::from_str(json).map_err(|why| why.to_string())?;
        match clip.short() {
            Some(list) => Err(format!("{}: {list} has not a row for each key", clip.name)),
            None => Ok(clip),
        }
    }

    /// The first of its lists that has not as many rows as there are keys.
    fn short(&self) -> Option<&'static str> {
        let keys = self.times.len();
        if keys < 2 {
            return Some("times");
        }
        let hands = [&self.hand_l, &self.hand_r];
        let holds = || hands.into_iter().flat_map(|hand| [&hand.a, &hand.b]);
        let feet = [&self.foot_l, &self.foot_r];
        let has = |name, counts: &[usize], row: usize| {
            (counts.iter().any(|count| *count != keys * row)).then_some(name)
        };
        // One that is left out is all zeroes.
        let may_have = |count: usize| if count == 0 { keys } else { count };
        let kneels: Vec<usize> = self.kneel.iter().map(|kneel| kneel.on.len()).collect();
        has("hips", &[self.hips.len()], 3)
            .or(has("hips_turn", &[self.hips_turn.len()], 4))
            .or(has("chest", &[self.chest.len()], 4))
            .or(has("head", &[self.head.len()], 4))
            .or(has("jaw", &[may_have(self.jaw.len())], 1))
            .or(has("kneel", &kneels, 1))
            .or(has("foot at", &feet.map(|foot| foot.at.len()), 3))
            .or(has("foot turn", &feet.map(|foot| foot.turn.len()), 4))
            .or(has("foot knee", &feet.map(|foot| foot.knee.len()), 3))
            .or(has("foot on", &feet.map(|foot| foot.on.len()), 1))
            .or(has("hand to_b", &hands.map(|hand| hand.to_b.len()), 1))
            .or(has("hand elbow", &hands.map(|hand| hand.elbow.len()), 3))
            .or(has("hand touch", &hands.map(|hand| hand.touch.len()), 1))
            .or(has("hand curl", &hands.map(|hand| hand.curl.len()), 1))
            .or(has("hand shrug", &hands.map(|hand| hand.shrug.len()), 2))
            .or(has(
                "hand index",
                &hands.map(|hand| may_have(hand.index.len())),
                1,
            ))
            .or((holds())
                .any(|held| [held.space.len(), held.at.len() / 3, held.turn.len() / 4] != [keys; 3])
                .then_some("hand hold"))
    }

    pub fn hips(&self, k: usize) -> (Vec3, Quat) {
        (v3(&self.hips, k), turn(&self.hips_turn, k))
    }
    pub fn chest(&self, k: usize) -> Quat {
        turn(&self.chest, k)
    }
    pub fn head(&self, k: usize) -> Quat {
        turn(&self.head, k)
    }
    pub fn foot(&self, side: Side) -> &Foot {
        match side {
            Side::L => &self.foot_l,
            Side::R => &self.foot_r,
        }
    }
    pub fn hand(&self, side: Side) -> &Hand {
        match side {
            Side::L => &self.hand_l,
            Side::R => &self.hand_r,
        }
    }
}
