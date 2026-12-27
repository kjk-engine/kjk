//! The clips of KOTOR and of Jedi Academy on a body, as Studio plays them.

use asset_ja::rig::{MoveStyle, Options, own_keys, retarget_with};
use asset_odyssey::anim::{AnimationIr, sample_orientation};
use asset_odyssey::model::ModelIr;
use body_motion::physique::Physique;
use character_gen::arms_out::{ArmsOut, Hold};
use character_gen::helper_joints::HelperJoint;
use character_gen::undressed::undressed;
use fmt_ja::animation_cfg::{AnimationConfig, Sequence};
use fmt_ja::ghoul2::{Gla, Glm};
use glam::{Affine3A, Quat, Vec3};
use loose::Frame;
use loose_wear::load::Models;
use vfs::Game;

use crate::cast::Cast;
use crate::settled::{Moves, Settled};

/// The body whose skeleton the clips of Jedi Academy are for.
const KYLE: &str = "models/players/kyle/model.glm";

/// The time in which the body goes over to its last pose (`--then`), in seconds.
const GOES_OVER: f32 = 0.25;

/// What stands after the name of a clip that is played without the turn of the arms.
pub const ARMS_DOWN: &str = " arms=0";

/// A clip on the body.
pub struct Clip {
    pub name: String,
    pub ir: AnimationIr,
    bound: Vec<Option<usize>>,
    /// The poses as the game corrects them. The old bodies have none.
    settled: Option<Settled>,
    /// The helper joints of the outfits on the body.
    joints: Vec<HelperJoint>,
    /// The turn of the upper arms that the outfits ask for, and what the arms do.
    arms: Option<(ArmsOut, Hold)>,
    scale: f32,
    /// How fast the character walks through the world meanwhile, in metres
    /// per second.
    pub speed: f32,
    /// How often the clip is played one after the other.
    pub times: u32,
    /// The pose that the body takes after the clip.
    pub then: Option<Vec<Frame>>,
    /// The way that the character faces, as an angle in radians from the front of the model.
    pub yaw: f32,
}

impl Clip {
    fn new(
        name: &str,
        (ir, moves): (AnimationIr, &Moves),
        body: &ModelIr,
        physique: Option<&Physique>,
        joints: &[HelperJoint],
    ) -> Clip {
        let (speed, times) = match name {
            "walk" => (1.75, 3),
            "run" => (5.4, 4),
            _ => (0.0, 1),
        };
        Clip {
            name: name.into(),
            bound: ir.bind(body),
            settled: physique.map(|physique| Settled::new(body, physique, &ir, moves)),
            joints: joints.to_vec(),
            arms: None,
            scale: body.animation_scale,
            ir,
            speed,
            times,
            then: None,
            yaw: 0.0,
        }
    }

    /// Turns the upper arms outward by `degrees`, as the game does for thick clothes. Hands
    /// that hold weapons (`armed`) keep their direction. A dead body has no turn.
    pub fn turn_arms(&mut self, body: &ModelIr, degrees: f32, armed: bool) {
        let dies = self.name == "die" || self.name.contains("DEATH");
        let hold = Hold {
            free: [if dies { 0.0 } else { 1.0 }; 2],
            keeps_way: [if armed { 1.0 } else { 0.0 }; 2],
        };
        self.arms = ArmsOut::new(&body.nodes, degrees).map(|rule| (rule, hold));
    }

    /// The time that the body moves, in seconds.
    pub fn length(&self) -> f32 {
        self.plays() + if self.then.is_some() { GOES_OVER } else { 0.0 }
    }

    fn plays(&self) -> f32 {
        self.ir.length * self.times as f32
    }

    /// The place of the model at `time`.
    pub fn place(&self, time: f32) -> Frame {
        let turn = Quat::from_rotation_z(self.yaw);
        let way = Vec3::Y * (self.speed * time.min(self.plays()));
        Frame::new(turn * way, turn)
    }

    /// The pose at `time`, each node in its parent's space. After its end,
    /// the last pose stays, or the body goes over to the pose `then`.
    pub fn pose(&self, body: &ModelIr, time: f32) -> Vec<Frame> {
        let last = |mut pose: Vec<Frame>| {
            let over = ((time - self.plays()) / GOES_OVER).clamp(0.0, 1.0);
            if let Some(then) = self.then.as_ref().filter(|_| over > 0.0) {
                for (own, then) in pose.iter_mut().zip(then) {
                    own.translation = own.translation.lerp(then.translation, over);
                    own.rotation = own.rotation.slerp(then.rotation, over);
                }
            }
            if let Some((rule, hold)) = &self.arms {
                let local = |node: usize| {
                    let at = pose.get(node)?;
                    Some((at.translation, at.rotation))
                };
                for (node, turn) in rule.turns(*hold, local).into_iter().flatten() {
                    pose[node].rotation = turn;
                }
            }
            self.follow(body, &mut pose);
            pose
        };
        let at = if time >= self.plays() {
            self.ir.length
        } else {
            time % self.ir.length.max(1e-3)
        };
        if let Some(settled) = &self.settled {
            return last(settled.at(at));
        }
        let pose = (body.nodes.iter().zip(&self.bound))
            .map(|(node, track)| {
                let (place, turn) =
                    self.ir
                        .local(*track, (node.translation, node.rotation), self.scale, at);
                Frame::new(place.into(), Quat::from_array(turn).normalize())
            })
            .collect();
        last(pose)
    }

    /// Puts the helper joints at their places. No clip moves them, because they follow the other
    /// bones.
    fn follow(&self, body: &ModelIr, pose: &mut [Frame]) {
        if self.joints.is_empty() {
            return;
        }
        let mut worlds: Vec<Frame> = Vec::with_capacity(pose.len());
        for (node, local) in body.nodes.iter().zip(&*pose) {
            let above = node.parent.map(|parent| worlds[parent]);
            worlds.push(above.map_or(*local, |above| above.then(*local)));
        }
        let place = |node: usize| {
            let Frame {
                rotation,
                translation,
            } = worlds[node];
            Affine3A::from_rotation_translation(rotation, translation)
        };
        for joint in &self.joints {
            if let Some(own) = joint.follow(|bone| Some(place(joint.bones[bone].node))) {
                let local = place(joint.main()).inverse() * own;
                let (_, turn, way) = local.to_scale_rotation_translation();
                pose[joint.node] = Frame::new(way, turn);
            }
        }
    }
}

/// Reads the clips `names` for the dressed body. `ja:` before a name means Jedi Academy.
pub fn load(cast: &Cast, names: &[String], game: Game) -> Result<Vec<Clip>, String> {
    let (body, joints) = (&cast.ir, &cast.joints);
    let discovery = vfs::discover(|name| std::env::var(name).ok());
    let mut models = Models::open(&discovery, game)?;
    let kotor = models.chain_clips(body)?;
    let find = |name: &str| {
        kotor
            .iter()
            .find(|clip| clip.name.eq_ignore_ascii_case(name))
    };
    // As in the game, the body stands on the soles of its shoes. Its clothes do not count.
    let physique = Physique::of(&undressed(body, &cast.skin()));
    let mut academy = None;
    let mut out = Vec::new();
    for name in names {
        let (ir, moves) = match name.strip_prefix("ja:") {
            None => {
                let ir = find(name).ok_or_else(|| format!("there is no clip {name}"))?;
                (ir.clone(), Moves::kotor(name))
            }
            Some(sequence) => {
                if academy.is_none() {
                    academy = Some(Academy::open(&discovery)?);
                }
                let academy = academy.as_ref().ok_or("no Jedi Academy")?;
                academy.clip(body, sequence, &find)?
            }
        };
        out.push(Clip::new(
            name,
            (ir, &moves),
            body,
            physique.as_ref(),
            joints,
        ));
    }
    Ok(out)
}

struct Academy {
    gla: Gla,
    cfg: AnimationConfig,
    sole: f32,
}

impl Academy {
    fn open(discovery: &vfs::Discovery) -> Result<Academy, String> {
        let install = discovery
            .get(Game::JediAcademy)
            .ok_or("Jedi Academy was not found")?;
        let index = vfs::DirIndex::of_install(install).map_err(|why| why.to_string())?;
        let stack = vfs::ja::JaStack::open(&index);
        let all = stack.base();
        let read = |name: &str| {
            let name = fmt_ja::game_path(name);
            let found = all
                .get(name.as_str())
                .ok_or_else(|| format!("{name}: not found"))?;
            stack.read(&name, found.source)
        };
        let glm = Glm::parse(&read(KYLE)?).map_err(|why| format!("{KYLE}: {why:?}"))?;
        let path = format!("{}.gla", fmt_ja::game_path(&glm.animation));
        let gla = Gla::parse(&read(&path)?).map_err(|why| format!("{path}: {why:?}"))?;
        let folder = path.rsplit_once('/').map_or("", |x| x.0);
        let cfg = AnimationConfig::parse(&read(&format!("{folder}/animation.cfg"))?);
        let low = (glm.lods.first().into_iter().flatten())
            .flat_map(|surface| surface.positions.iter().map(|p| p[2]))
            .fold(f32::MAX, f32::min);
        Ok(Academy {
            gla,
            cfg,
            sole: if low == f32::MAX {
                0.0
            } else {
                low * asset_ja::UNIT
            },
        })
    }

    fn sequence(&self, name: &str) -> Result<&Sequence, String> {
        (self
            .cfg
            .sequences
            .iter()
            .find(|s| s.name.eq_ignore_ascii_case(name)))
        .ok_or_else(|| format!("there is no sequence {name}"))
    }

    /// The clip `name` on the body, as `kjk_studio::anim_catalog` makes it.
    fn clip<'a>(
        &self,
        body: &ModelIr,
        name: &str,
        kotor: &dyn Fn(&str) -> Option<&'a AnimationIr>,
    ) -> Result<(AnimationIr, Moves), String> {
        // Studio plays this cut with the moves before and after it.
        let parts: &[&str] = match name {
            "BOTH_A3_T__B_" => &["BOTH_S3_S1_T_", "BOTH_A3_T__B_", "BOTH_R3_B__S1"],
            _ => &[name],
        };
        let mut moves = Vec::new();
        for (at, part) in parts.iter().enumerate() {
            let blend = match at {
                0 => 0.0,
                _ => asset_ja::blend_ms(Some(parts[at - 1]), part, false),
            };
            moves.push((self.sequence(part)?, blend));
        }
        let (cues, length) = asset_ja::chain(&self.gla, &moves).ok_or("frames past the end")?;
        let baked = asset_ja::g2::bake(&self.gla, &cues, length.max(40.0), 10.0, name);
        let stance = match name {
            "BOTH_BUTTERFLY_LEFT" => "g4r1",
            n if n.contains("KICK") || n.contains("FORCE") => "pause1",
            _ => "g2r1",
        };
        let finger = |node: &str| {
            let node = node.to_ascii_lowercase();
            node.ends_with("_g") && (node.contains("fngr") || node.contains("thumb"))
        };
        let hold = (kotor(stance).iter().flat_map(|clip| &clip.tracks))
            .filter(|track| finger(&track.node))
            .filter_map(|track| {
                Some((
                    track.node.clone(),
                    sample_orientation(&track.orientations, 0.0)?,
                ))
            })
            .collect();
        let options = Options {
            hold,
            ja_sole: self.sole,
            style: MoveStyle::Auto,
            ..Options::default()
        };
        let mut ir = retarget_with(body, &self.gla, &baked, &options);
        // In play the head turns to what it looks at, and not as the clip has it.
        (ir.tracks).retain(|track| !track.node.eq_ignore_ascii_case("headhook"));
        let keys = own_keys(body, &self.gla, &baked, &options).unwrap_or_else(Vec::new);
        Ok((ir, Moves::academy(name, keys)))
    }
}
