//! Plays the clips on the bodies and measures them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use asset_ja::rig::{self, Grip};
use asset_odyssey::anim::AnimationIr;
use asset_odyssey::model::ModelIr;
use fmt_ja::animation_cfg::AnimationConfig;
use fmt_ja::ghoul2::{Gla, Glm};
use glam::{Affine3A, Quat, Vec3};
use map_build::ja_files::Files;
use serde::{Deserialize, Serialize};
use vfs::{Discovery, Game};

use body_motion::feet::Ground;
use body_motion::hold::{Hold, Holding};
use body_motion::kit::{Grips, Kit};
use body_motion::pose::{Joint, Pose, locals};
use body_motion::settle::{Hands, Settle, Stand, Step};

use crate::checks::{self, Check, Found, Pair, measure};
use crate::clips::{self, Group, Kind};
use crate::facts::{self, Facts, InHand};
use crate::figure::{Figure, Part, Side, affine};
use crate::picture::{Camera, Canvas, METAL};
use crate::source::{Install, humanoid};
use crate::subject::{HANDS, Moment, Subject};
use crate::weapon::{Held, Weapon};

/// What the audit measures, and how much of it.
#[derive(Debug, Clone)]
pub struct Order {
    /// Mod folders with the tested bodies.
    pub mods: Vec<PathBuf>,
    pub bodies: Vec<Body>,
    /// `k1`, `tsl`, `ja`.
    pub games: Vec<String>,
    /// Only clips whose name holds one of these words.
    pub only: Vec<String>,
    /// Also the clips of the actors in the cutscenes.
    pub scenes: bool,
    /// A list of clips made for other skeletons (`anim_retarget::list`). The
    /// files lie next to it.
    pub modern: Option<PathBuf>,
    /// Measure the poses as the clips have them, without `body_motion`'s
    /// corrections.
    pub raw: bool,
    /// Corrections that are left out.
    pub without: Vec<Step>,
    /// Every weapon is where it hits, as lightsabers are in the game's fights.
    pub hits: bool,
    pub jobs: usize,
}

/// A tested body, and the retail body that its clips were made for.
#[derive(Debug, Clone)]
pub struct Body {
    /// How the report calls it.
    pub name: String,
    pub model: String,
    pub head: String,
    pub original: String,
    pub original_head: String,
    /// The height as a share of the model's own height.
    pub size: f32,
}

impl Body {
    pub fn woman() -> Body {
        Body {
            name: "woman".into(),
            model: "p_bastilaba".into(),
            head: "p_bastilah".into(),
            original: "pfbam".into(),
            original_head: "pfhc01".into(),
            size: 1.0,
        }
    }

    pub fn man() -> Body {
        Body {
            name: "man".into(),
            model: "p_carthba".into(),
            head: "p_carthh".into(),
            original: "pmbam".into(),
            original_head: "pmhc01".into(),
            size: 1.0,
        }
    }
}

/// One clip on one body.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub game: String,
    /// The model that holds the clip.
    pub source: String,
    pub clip: String,
    pub body: String,
    pub group: String,
    pub held: String,
    pub length: f32,
    /// How much longer the strides are than the original's.
    pub stride: Option<f32>,
    /// The game plays it in the air, so the floor was not checked.
    #[serde(default)]
    pub air: bool,
    /// How much the clip changes the length of the original's bones, as a
    /// share of it.
    #[serde(default)]
    pub stretched: f32,
    pub found: Vec<Found>,
}

/// A body with everything that its clips need.
struct Tested {
    body: Body,
    subject: Subject,
    original: Subject,
    /// The hand poses of KOTOR's ready stances, by the weapon's number.
    fingers: BTreeMap<u8, Vec<(String, [f32; 4])>>,
    /// How the original has its weapons in the left and the right hand in the
    /// same stances.
    stances: BTreeMap<u8, [Option<InHand>; 2]>,
    /// What corrects its poses, and its hands round each weapon.
    fit: Option<Fit>,
}

struct Fit {
    kit: Kit,
    /// The weapons that a body holds, and its hands round them once a clip
    /// has asked for them.
    held: BTreeMap<Held, (InHands, OnceLock<Grips>)>,
}

/// The weapons of the right and the left hand.
type InHands = [Option<Arc<body_motion::kit::Weapon>>; 2];

/// The pixels of one picture of a hand.
const HAND: usize = 330;

/// A hand round its weapon from the back of the hand, the thumb's side, the
/// palm and the fingertips, into the column of `sheet` that starts at `left`.
/// A fifth picture looks straight at `spot`, a point and the way out of the
/// skin there, from close by and without the weapon.
fn hand_views(
    sheet: &mut Canvas,
    left: usize,
    side: Side,
    (figure, nodes): (&Figure, &[Affine3A]),
    weapon: Option<&Weapon>,
    spot: Option<(Vec3, Vec3)>,
) {
    let node = |name: &str| {
        let name = format!("{}{name}", side.letter());
        figure
            .ir
            .nodes
            .iter()
            .position(|n| n.name.eq_ignore_ascii_case(&name))
            .map(|i| nodes[i])
    };
    let (Some(wrist), Some(index), Some(middle), Some(small), Some(hangs)) = (
        node("hand_g"),
        node("afngrb_g"),
        node("bfngrb_g"),
        node("dfngrb_g"),
        node("hand"),
    ) else {
        return;
    };
    let at = |a: Affine3A| Vec3::from(a.translation);
    let ahead = (at(middle) - at(wrist)).normalize_or(Vec3::Y);
    let across = (at(index) - at(small)).normalize_or(Vec3::X);
    let back =
        across.cross(ahead).normalize_or(Vec3::Z) * if side == Side::Left { 1.0 } else { -1.0 };
    let wanted = |part: Part| match part {
        Part::Hand(s) | Part::Finger(s, _) | Part::Forearm(s) => s == side,
        _ => false,
    };
    for (row, from) in [back, across, -back, ahead].into_iter().enumerate() {
        let mut picture = Canvas::new(HAND, HAND);
        let camera = Camera {
            at: at(middle).lerp(at(hangs), 0.6),
            from,
            tall: 0.24,
        };
        let view = (0, HAND);
        picture.parts(view, &camera, (figure, nodes), wanted);
        if let Some(weapon) = weapon {
            picture.solid(view, &camera, hangs, &weapon.triangles, METAL);
        }
        sheet.paste(&picture, (left, row * HAND));
    }
    if let Some((at, from)) = spot {
        let mut picture = Canvas::new(HAND, HAND);
        let camera = Camera {
            at,
            from,
            tall: 0.08,
        };
        picture.parts((0, HAND), &camera, (figure, nodes), wanted);
        sheet.paste(&picture, (left, 4 * HAND));
    }
}

/// How each body's hands close round each weapon, as text and as a sheet of
/// pictures for each body: every fitted hand, and to its right the
/// original's.
pub fn grips(
    discovery: &Discovery,
    order: &Order,
    folder: Option<&std::path::Path>,
) -> Result<String, String> {
    use std::fmt::Write as _;
    let install = Install::open(discovery, Game::Kotor1, &order.mods)?;
    let weapons: BTreeMap<&'static str, Weapon> = Held::ARMED
        .iter()
        .filter_map(|held| held.model())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(|name| Weapon::load(&install, name).map(|w| (name, w)))
        .collect::<Result<_, _>>()?;
    let mut text = String::new();
    for body in &order.bodies {
        let ir = install.need(&body.model)?;
        let tested = Tested::new(&install, body, &install.clips(&ir)?)?;
        let kit = kit(&ir, &install.clips(&ir)?).ok_or("not one of the new bodies")?;
        let fit = Fit::new(kit, &weapons);
        let physique = &fit.kit.physique;
        // Hilts and guns.
        let mut sheets = [0, 1].map(|_| (Canvas::new(HAND * 8, HAND * 4), 0));
        for (held, gripped) in fit
            .held
            .keys()
            .filter_map(|held| Some((held, fit.grips(*held)?)))
        {
            let Some(weapon) = held.model().and_then(|name| weapons.get(name)) else {
                continue;
            };
            for side in held.hands() {
                let Some(grasp) = &gripped.hands[side.index()] else {
                    continue;
                };
                let arm = &physique.arms[side.index()];
                let mut hands = [None, None];
                hands[side.index()] = Some(weapon);
                let told = |local: Vec<Joint>, posed: &mut Vec<Vec3>| {
                    let pose = Pose::new(&physique.skeleton, local);
                    let nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
                    let hold = tested.subject.moment(&nodes, hands, &[], posed).holds[side.index()]
                        .unwrap_or(crate::subject::Hold::default());
                    let mm = |d: f32| format!("{:5.1}", d * 1000.0);
                    format!(
                        "palm {} fingers {}",
                        mm(hold.palm),
                        hold.fingers.map(mm).join(" ")
                    )
                };
                let mut posed = Vec::new();
                let mut ready = physique.skeleton.rest.clone();
                for (name, turn) in tested.hold(*held) {
                    if let Some(joint) = physique.skeleton.joint(&name.to_ascii_lowercase()) {
                        ready[joint].turn = Quat::from_array(turn).normalize();
                    }
                }
                let was = told(ready.clone(), &mut posed);
                ready[arm.weapon].turn = grasp.hang.turn;
                let mut pose = Pose::new(&physique.skeleton, ready);
                let holding = Holding {
                    weapon: &weapon.shape.field,
                    grasp,
                };
                Hold::held().settle(physique, &mut pose, (holding, 0.0, None), (0.03, false));
                let now = told(pose.local.clone(), &mut posed);
                // The right hand holds each of two weapons as it holds one.
                let again = *side == Side::Right && matches!(held, Held::Dual | Held::Pistols);
                if folder.is_some() && !again {
                    let (sheet, column) = &mut sheets[usize::from(*held >= Held::Pistol)];
                    if let Some(drive) = &physique.drive {
                        drive.drive(&mut pose);
                    }
                    let nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
                    hand_views(
                        sheet,
                        *column * HAND,
                        *side,
                        (&tested.subject.figure, &nodes),
                        Some(weapon),
                        None,
                    );
                    let own = &tested.original.figure;
                    let bones = body_motion::pose::Skeleton::of(&own.ir);
                    let mut ready = bones.rest.clone();
                    for (name, turn) in tested.hold(*held) {
                        if let Some(joint) = bones.joint(&name.to_ascii_lowercase()) {
                            ready[joint].turn = Quat::from_array(turn).normalize();
                        }
                    }
                    if let Some(joint) = bones.joint(if *side == Side::Right {
                        "rhand"
                    } else {
                        "lhand"
                    }) {
                        ready[joint].turn = grasp.hang.turn;
                    }
                    let nodes: Vec<Affine3A> = Pose::new(&bones, ready)
                        .global
                        .iter()
                        .map(|j| j.affine())
                        .collect();
                    hand_views(
                        sheet,
                        (*column + 1) * HAND,
                        *side,
                        (own, &nodes),
                        Some(weapon),
                        None,
                    );
                    *column += 2;
                }
                let _ = writeln!(
                    text,
                    "{} {held:?} {side:?}: ready {was} | fitted {now} | weapon moved {:.1} mm {:?}, palm of {} points",
                    body.name,
                    grasp.shift.length() * 1000.0,
                    grasp
                        .angles
                        .iter()
                        .map(|a| a.map(|x| x.to_degrees().round() as i32))
                        .collect::<Vec<_>>(),
                    arm.palm.len(),
                );
            }
        }
        // The bare hands closed to fists.
        let mut fists = Canvas::new(HAND * 2, HAND * 4);
        for (side, arm) in Side::BOTH.into_iter().zip(&physique.arms) {
            let mut fist = Pose::new(&physique.skeleton, physique.skeleton.rest.clone());
            for (finger, turns) in arm.fingers.iter().zip(&arm.fist) {
                for (joint, turn) in finger.joints.into_iter().zip(turns) {
                    fist.local[joint].turn = *turn;
                }
            }
            fist.update();
            if let Some(drive) = &physique.drive {
                drive.drive(&mut fist);
            }
            let nodes: Vec<Affine3A> = fist.global.iter().map(|j| j.affine()).collect();
            hand_views(
                &mut fists,
                side.index() * HAND,
                side,
                (&tested.subject.figure, &nodes),
                None,
                None,
            );
            let bends: Vec<_> = (arm.fingers.iter().zip(&arm.fist))
                .map(|(finger, turns)| {
                    finger
                        .angles(&physique.skeleton, *turns)
                        .map(|a| a.to_degrees().round() as i32)
                })
                .collect();
            let _ = writeln!(text, "{} fist {side:?}: {bends:?}", body.name);
        }
        if let Some(folder) = folder {
            fists.save(&folder.join(format!("hands_{}_fists.png", body.name)))?;
            for ((sheet, _), kind) in sheets.iter().zip(["hilts", "guns"]) {
                sheet.save(&folder.join(format!("hands_{}_{kind}.png", body.name)))?;
            }
        }
    }
    Ok(text)
}

/// The hands of each body round every weapon of `baseitems.2da`, a line for
/// each: how far the palm is off the grip and how deep each finger goes into
/// it (mm). `folder` gets sheets of pictures, each weapon in a column.
pub fn armoury(
    install: &Install,
    order: &Order,
    folder: Option<&std::path::Path>,
    tell: &dyn Fn(&str),
) -> Result<Vec<String>, String> {
    const COLUMNS: usize = 8;
    let table = (install.resolver)
        .read("baseitems", fmt_odyssey::ResType::TWO_DA)
        .ok_or("there is no baseitems.2da")?;
    let table = fmt_odyssey::twoda::TwoDa::parse(&table).map_err(|e| e.to_string())?;
    let models = install.resolver.names(fmt_odyssey::ResType::MDL);
    // The number of the ready stance for each kind in `weaponwield`.
    let stance = |wield: i64| match wield {
        1..=3 => Some(wield as u8),
        4 => Some(Held::Pistol.wield()),
        5 => Some(Held::Rifle.wield()),
        6 => Some(Held::Heavy.wield()),
        _ => None,
    };
    let mut wanted: BTreeMap<String, u8> = BTreeMap::new();
    for row in 0..table.row_labels.len() {
        let (Some(class), Some(wield)) = (
            table.resref(row, "itemclass"),
            table.int(row, "weaponwield").and_then(stance),
        ) else {
            continue;
        };
        let stem = format!("{}_", class.to_ascii_lowercase());
        for name in models.iter().filter(|name| name.starts_with(&stem)) {
            wanted.insert(name.clone(), wield);
        }
    }
    wanted.retain(|name, _| order.only.is_empty() || order.only.iter().any(|w| name.contains(w)));
    let mut lines = Vec::new();
    let left = std::env::var("KJK_SIDE").is_ok_and(|side| side == "left");
    let side = if left { Side::Left } else { Side::Right };
    if left {
        // The left hand holds the second weapon of a pair.
        for wield in wanted.values_mut() {
            *wield = match *wield {
                w if w == Held::Pistol.wield() => Held::Pistols.wield(),
                w if w == Held::Single.wield() => Held::Dual.wield(),
                w => w,
            };
        }
    }
    for body in &order.bodies {
        let ir = install.need(&body.model)?;
        let clips = install.clips(&ir)?;
        let tested = Tested::new(install, body, &clips)?;
        let kit = kit(&ir, &clips).ok_or("not one of the new bodies")?;
        let physique = &kit.physique;
        let mut sheet = (Canvas::new(HAND * COLUMNS, HAND * 5), 0, 0);
        let mut posed = Vec::new();
        let figure = &tested.subject.figure;
        figure.skin(&figure.rest_nodes(), &mut posed);
        let skin = crate::corners::Skin::new(figure, &posed);
        // Many weapons differ only in their picture.
        let mut shapes: BTreeMap<(u8, Vec<[i32; 3]>), &str> = BTreeMap::new();
        for (name, &wield) in &wanted {
            let ir = match install.need(name) {
                Ok(ir) => ir,
                Err(error) => {
                    lines.push(format!("{} {name}: {error}", body.name));
                    continue;
                }
            };
            let gun = wield >= Held::Pistol.wield();
            let weapon = Weapon::of(name, &ir, gun);
            if weapon.triangles.is_empty() {
                lines.push(format!("{} {name}: it has no shape", body.name));
                continue;
            }
            let tenth_mm = |p: &Vec3| (*p * 1e4).round().as_ivec3().to_array();
            let shape = weapon.triangles.iter().flatten().map(tenth_mm).collect();
            if let Some(same) = shapes.insert((wield, shape), name) {
                lines.push(format!("{} {name:20} has the shape of {same}", body.name));
                tell(&lines[lines.len() - 1]);
                continue;
            }
            let from = std::time::Instant::now();
            let weapons = Side::BOTH.map(|s| (s == side).then(|| weapon.shape.clone()));
            let fitted = kit.grips(wield, weapons);
            let Some(grasp) = &fitted.hands[side.index()] else {
                continue;
            };
            let mut pose = Pose::new(&physique.skeleton, kit.stance(wield).to_vec());
            let holding = Holding {
                weapon: &weapon.shape.field,
                grasp,
            };
            Hold::held().settle(physique, &mut pose, (holding, 0.0, None), (0.03, false));
            if let Some(drive) = &physique.drive {
                drive.drive(&mut pose);
            }
            let nodes: Vec<Affine3A> = pose.global.iter().map(|j| j.affine()).collect();
            let hold = tested
                .subject
                .moment(
                    &nodes,
                    Side::BOTH.map(|s| (s == side).then_some(&weapon)),
                    &[],
                    &mut posed,
                )
                .holds[side.index()]
            .unwrap_or(crate::subject::Hold::default());
            let deepest = hold.fingers.into_iter().fold(f32::MAX, f32::min);
            let nearest = hold.fingers[1..].iter().copied().fold(f32::MIN, f32::max);
            let thumb = if gun {
                grasp.thumb_round(physique)
            } else {
                grasp.thumb_over(physique, &weapon.shape.field)
            };
            let bones = grasp.bones_out(physique, &weapon.shape.field);
            let curls = grasp.curls_beside(physique, &weapon.shape.field);
            figure.skin(&nodes, &mut posed);
            let (at, corner) = (skin.corners(&posed).into_iter().enumerate())
                .max_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                .unwrap_or((0, 0.0));
            let bone = (figure.carriers(skin.first[at] as usize))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map_or("", |(node, ..)| &figure.ir.nodes[node].name);
            let past = [
                (gun && thumb < 0.0, "thumb beside the fingers"),
                (!gun && thumb < 50.0, "thumb behind the hilt"),
                (bones < 0.0, "finger through it"),
                (gun && curls > 0.6, "fingers beside the grip"),
                (hold.palm > 0.01, "palm off"),
                (hold.palm < -0.003, "palm in"),
                (deepest < -0.003, "finger in"),
                (nearest > 0.01, "finger off"),
            ];
            let past: Vec<&str> = past.iter().filter(|p| p.0).map(|p| p.1).collect();
            lines.push(format!(
                "{} {name:20} stance {wield}  palm {:5.1}  thumb {:5.1}  bones {:5.1}  beside {curls:4.1}  corner {:4.1} at {bone:10}  fingers {}  second {}  {} ms  {}",
                body.name,
                hold.palm * 1000.0,
                if gun { thumb * 1000.0 } else { thumb },
                bones * 1000.0,
                corner * 1000.0,
                hold.fingers
                    .map(|d| format!("{:5.1}", d * 1000.0))
                    .join(" "),
                match &fitted.second {
                    Some(body_motion::kit::Taken::Gun(support)) =>
                        format!("under it at {:.2?} m", support.range()),
                    Some(body_motion::kit::Taken::Cup(_)) => "round the fist".into(),
                    Some(body_motion::kit::Taken::Hilt(_)) => "on the hilt".into(),
                    None => "none".into(),
                },
                from.elapsed().as_millis(),
                past.join(", "),
            ));
            tell(&lines[lines.len() - 1]);
            if let Some(folder) = folder {
                hand_views(
                    &mut sheet.0,
                    sheet.1 * HAND,
                    side,
                    (figure, &nodes),
                    Some(&weapon),
                    Some((posed[skin.first[at] as usize], skin.way_out(&posed, at))),
                );
                sheet.1 += 1;
                if sheet.1 == COLUMNS {
                    let file = format!("armoury_{}_{}.png", body.name, sheet.2);
                    sheet.0.save(&folder.join(file))?;
                    sheet = (Canvas::new(HAND * COLUMNS, HAND * 5), 0, sheet.2 + 1);
                }
            }
        }
        if let Some(folder) = folder.filter(|_| sheet.1 > 0) {
            let file = format!("armoury_{}_{}.png", body.name, sheet.2);
            sheet.0.save(&folder.join(file))?;
        }
    }
    Ok(lines)
}

impl Fit {
    fn new(kit: Kit, weapons: &BTreeMap<&'static str, Weapon>) -> Fit {
        let held = (Held::ARMED.into_iter())
            .filter_map(|held| {
                let weapon = &weapons.get(held.model()?)?.shape;
                let hands =
                    Side::BOTH.map(|side| held.hands().contains(&side).then(|| weapon.clone()));
                Some((held, (hands, OnceLock::new())))
            })
            .collect();
        Fit { kit, held }
    }

    /// The hands round `held`.
    fn grips(&self, held: Held) -> Option<&Grips> {
        let (weapons, grips) = self.held.get(&held)?;
        Some(grips.get_or_init(|| self.kit.grips(held.wield(), weapons.clone())))
    }

    /// The joints of every moment, corrected. `ground` is how the ground
    /// runs under the model (metres each second).
    fn settled(
        &self,
        (locals, keys): (&[Vec<Joint>], &[rig::OwnKey]),
        (kind, step, ground): (Kind, f32, Vec3),
        (own, share): (f32, f32),
        (without, hits): (&[Step], bool),
    ) -> Vec<Vec<Affine3A>> {
        let physique = &self.kit.physique;
        let hands = Hands {
            hits,
            own,
            ..self
                .grips(kind.held)
                .map_or_else(Hands::default, |grips| grips.hands(own))
        };
        let mut settle = Settle::without(without);
        let mut one = |at: usize, step: f32| {
            let mut pose = Pose::new(&physique.skeleton, locals[at].clone());
            let stand = Stand {
                step,
                ground: Ground::runs(ground * step),
                share,
                own,
                soles: keys.get(at).map(|key| key.soles),
            };
            let hands = Hands {
                both: keys.get(at).and_then(|key| key.second),
                fingers: keys.get(at).and_then(|key| key.fingers),
                ..hands
            };
            if kind.staged {
                settle.staged(physique, &mut pose, step, hands);
            } else {
                settle.settle(physique, &mut pose, stand, hands);
            }
            pose.global.iter().map(|j| j.affine()).collect::<Vec<_>>()
        };
        // A loop has run once before, and for a while at least.
        if kind.looped && locals.len() > 2 {
            let lead = ((0.6 / step) as usize).clamp(locals.len() - 1, 4 * locals.len());
            for i in (1..=lead).rev() {
                let last = locals.len() - 1;
                one(last - 1 - (i - 1) % last, step);
            }
        }
        (0..locals.len()).map(|at| one(at, step)).collect()
    }
}

/// The model as a character of another height has it. Every length changes by
/// the same share.
fn sized(mut ir: ModelIr, size: f32) -> ModelIr {
    let place = |place: &mut [f32; 3]| place.iter_mut().for_each(|x| *x *= size);
    let matrix = |rows: &mut [[f32; 4]; 4]| rows[..3].iter_mut().for_each(|row| row[3] *= size);
    ir.id = asset_odyssey::model::fresh_id();
    ir.animation_scale *= size;
    for node in &mut ir.nodes {
        place(&mut node.translation);
        matrix(&mut node.world);
    }
    for mesh in &mut ir.meshes {
        mesh.positions.iter_mut().for_each(place);
        if let Some(skin) = &mut mesh.skin {
            skin.inverse_binds.iter_mut().for_each(matrix);
            skin.rest_inverse_binds.iter_mut().for_each(matrix);
        }
    }
    ir
}

fn figure(install: &Install, name: &str, head: &str, size: f32) -> Result<Figure, String> {
    let ir = sized(install.need(name)?, size);
    // The new bodies hold the bare skin and the dressed skin. The dressed
    // one with its underwear is drawn.
    let dressed = ir
        .nodes
        .iter()
        .any(|n| n.name.eq_ignore_ascii_case("mhr_body_clothed"));
    let mut figure = Figure::new(ir, |mesh| {
        !dressed || !mesh.to_ascii_lowercase().starts_with("mhr_body_bare")
    });
    let head = Figure::new(sized(install.need(head)?, size), |mesh| {
        // The hero heads name their face otherwise.
        let mesh = mesh.to_ascii_lowercase();
        mesh == "head" || mesh.starts_with("hd_face")
    });
    // A face of many points is in several meshes.
    let faces: Vec<&str> = (head.layers.iter())
        .map(|layer| layer.name.as_str())
        .filter(|name| name.to_ascii_lowercase().starts_with("hd_face"))
        .collect();
    for mesh in if faces.is_empty() {
        vec!["head"]
    } else {
        faces
    } {
        figure.hang(&head, mesh, "headhook", Part::Head)?;
    }
    Ok(figure)
}

pub(crate) fn is_finger(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.len() > 2
        && name.starts_with(['l', 'r'])
        && name.ends_with("_g")
        && (name[2..].starts_with("fngr") || name[1..].starts_with("thumb"))
}

fn finger_hold(clip: &AnimationIr) -> Vec<(String, [f32; 4])> {
    clip.tracks
        .iter()
        .filter(|t| is_finger(&t.node))
        .filter_map(|t| {
            let turn = asset_odyssey::anim::sample_orientation(&t.orientations, 0.0)?;
            Some((t.node.clone(), turn))
        })
        .collect()
}

/// A new body with its ready stances. `None` for a retail body.
fn kit(ir: &ModelIr, clips: &BTreeMap<String, (String, AnimationIr)>) -> Option<Kit> {
    Kit::new(ir, &|number| {
        Some(Arc::new(clips.get(&format!("g{number}r1"))?.1.clone()))
    })
}

impl Tested {
    fn new(
        install: &Install,
        body: &Body,
        all: &BTreeMap<String, (String, AnimationIr)>,
    ) -> Result<Tested, String> {
        let make = |name: &str, head: &str, size: f32| -> Result<Subject, String> {
            let figure = figure(install, name, head, size)?;
            let nodes = figure.ir.nodes.len();
            Ok(Subject::new(
                figure,
                Affine3A::IDENTITY,
                vec![Vec3::ZERO; nodes],
            ))
        };
        let fingers = (1..=9u8)
            .filter_map(|n| Some((n, finger_hold(&all.get(&format!("g{n}r1"))?.1))))
            .collect();
        let subject = make(&body.model, &body.head, body.size)?;
        let original = make(&body.original, &body.original_head, 1.0)?;
        let stances = (1..=9u8)
            .filter_map(|n| {
                let clip = &all.get(&format!("g{n}r1"))?.1;
                let bound = clip.bind(&original.figure.ir);
                let nodes = original.figure.nodes_at(clip, &bound, 0.0);
                let now = original.moment(&nodes, [None, None], &[], &mut Vec::new());
                let hold = |side: Side| {
                    let weapon = nodes[original.weapon_nodes[side.index()]?];
                    Some(InHand::of(&now.joints[HANDS[side.index()]], &weapon))
                };
                Some((n, Side::BOTH.map(hold)))
            })
            .collect();
        Ok(Tested {
            subject,
            original,
            body: body.clone(),
            fingers,
            stances,
            fit: None,
        })
    }

    /// The fingers round `held`, as the game closes them: the right hand's
    /// from the weapon's ready stance, the left's round a hilt.
    fn hold(&self, held: Held) -> Vec<(String, [f32; 4])> {
        let from = |number: u8, side: char| {
            self.fingers
                .get(&number)
                .into_iter()
                .flatten()
                .filter(move |(name, _)| name.to_ascii_lowercase().starts_with(side))
                .cloned()
        };
        let (right, left) = match held {
            Held::Staff => (3, 3),
            Held::Dual => (4, 4),
            Held::Single => (2, 4),
            other => (other.wield(), other.wield()),
        };
        from(right, 'r').chain(from(left, 'l')).collect()
    }
}

/// Jedi Academy's body, its skeleton and its sequences.
pub struct Academy {
    pub glm: Glm,
    pub gla: &'static Gla,
    pub config: AnimationConfig,
    pub sole: f32,
    pub hands: [Option<asset_ja::Bolt>; 2],
    /// The blade's direction in the space of the hilts that its hands hold,
    /// one for a single blade and one for a staff.
    pub blades: [Vec3; 2],
    /// How its hands have their hilts when it stands ready.
    stance: OnceLock<[Option<InHand>; 2]>,
}

const KYLE: &str = "models/players/kyle/model.glm";

impl Academy {
    pub fn open(discovery: &Discovery) -> Result<Academy, String> {
        let stack = map_build::ja_files::stack(discovery)?;
        let files = Files::base(&stack);
        let read = |path: &str| files.read(path).ok_or_else(|| format!("{path}: not found"));
        let glm = Glm::parse(&read(KYLE)?).map_err(|e| format!("{KYLE}: {e:?}"))?;
        let gla_path = format!("{}.gla", fmt_ja::game_path(&glm.animation));
        let gla = Gla::parse(&read(&gla_path)?).map_err(|e| format!("{gla_path}: {e:?}"))?;
        let folder = gla_path.rsplit_once('/').map_or("", |f| f.0);
        let config = AnimationConfig::parse(&read(&format!("{folder}/animation.cfg"))?);
        let low = glm
            .lods
            .first()
            .into_iter()
            .flatten()
            .flat_map(|s| s.positions.iter().map(|p| p[2]))
            .fold(f32::MAX, f32::min);
        let names: Vec<String> = files
            .names()
            .filter(|n| n.starts_with("ext_data/sabers/") && n.ends_with(".sab"))
            .map(str::to_string)
            .collect();
        let blade = |name: &str| -> Result<Vec3, String> {
            let saber = names
                .iter()
                .find_map(|n| asset_ja::saber(&files.read(n)?, name))
                .ok_or_else(|| format!("no saber {name}"))?;
            let path = fmt_ja::game_path(&saber.model);
            let hilt = Glm::parse(&read(&path)?).map_err(|e| format!("{path}: {e:?}"))?;
            let tag = asset_ja::blade_tags(&hilt, 1);
            let bolt = tag
                .first()
                .and_then(|tag| asset_ja::bolt(&hilt, tag))
                .ok_or_else(|| format!("{path}: no blade"))?;
            // A blade leaves its tag along the tag's -X.
            Ok(-Vec3::new(
                bolt.matrix[0][0],
                bolt.matrix[1][0],
                bolt.matrix[2][0],
            ))
        };
        Ok(Academy {
            hands: ["*l_hand", "*r_hand"].map(|tag| asset_ja::bolt(&glm, tag)),
            blades: [blade("single_1")?, blade("dual_1")?],
            stance: OnceLock::new(),
            sole: if low < f32::MAX {
                low * asset_ja::UNIT
            } else {
                0.0
            },
            gla: Box::leak(Box::new(gla)),
            glm,
            config,
        })
    }

    /// Jedi Academy's own body, in KOTOR's space.
    pub fn subject(&self) -> Subject {
        let ir = asset_ja::model(&self.glm, self.gla, &BTreeMap::new());
        let axes = Affine3A::from_rotation_translation(
            Quat::from_rotation_z(std::f32::consts::PI),
            Vec3::Z * asset_ja::ORIGIN_HEIGHT,
        );
        let mut joint_at = vec![Vec3::ZERO];
        joint_at.extend(self.gla.bones.iter().map(|bone| {
            let m = &bone.base_pose;
            Vec3::new(m[0][3], m[1][3], m[2][3]) * asset_ja::UNIT
        }));
        // The base pose stands on the origin, and clips stand under it.
        let mut figure = Figure::new(ir, |_| true);
        figure.rest.clear();
        let mut subject = Subject::new(
            figure,
            Affine3A::from_quat(Quat::from_rotation_z(std::f32::consts::PI)),
            joint_at,
        );
        subject.axes = axes;
        subject
    }

    /// How `kyle` has a hilt in each hand in its ready stances.
    fn stances(&self, kyle: &Subject) -> [Option<InHand>; 2] {
        let names = ["BOTH_SABERDUAL_STANCE", "BOTH_STAND2"];
        Side::BOTH.map(|side| {
            let name = names[side.index()];
            let sequence =
                (self.config.sequences.iter()).find(|s| s.name.eq_ignore_ascii_case(name))?;
            let (cues, long) = asset_ja::chain(self.gla, &[(sequence, 0.0)])?;
            let baked = asset_ja::g2::bake(self.gla, &cues, long.max(40.0), 10.0, name);
            let bound = baked.bind(&kyle.figure.ir);
            let nodes = kyle.figure.nodes_at(&baked, &bound, 0.0);
            let line = self.blade(kyle.axes, &nodes, side, self.blades[0])?;
            let now = kyle.moment(&nodes, [None, None], &[], &mut Vec::new());
            Some(InHand::line(&now.joints[HANDS[side.index()]], line))
        })
    }

    /// A blade in Jedi Academy's hand, with the bones at `nodes` (node 0 is
    /// the model itself).
    fn blade(
        &self,
        axes: Affine3A,
        nodes: &[Affine3A],
        side: Side,
        way: Vec3,
    ) -> Option<[Vec3; 2]> {
        let bolt = self.hands[side.index()].as_ref()?;
        let at = axes * nodes[bolt.bone + 1] * affine(&bolt.matrix);
        Some([0.1, 1.05].map(|far| at.transform_point3(way * far)))
    }

    /// Whether Jedi Academy's left fist is on the hilt in the right hand. On a
    /// `staff` it may hold the other way round.
    fn second_on(&self, nodes: &[Affine3A], way: Vec3, staff: bool) -> bool {
        let [Some(left), Some(right)] = &self.hands else {
            return false;
        };
        let at = |bolt: &asset_ja::Bolt| nodes[bolt.bone + 1] * affine(&bolt.matrix);
        let (left, right) = (at(left), at(right));
        let line = right.transform_vector3(way).normalize_or_zero();
        let off = Vec3::from(left.translation - right.translation);
        let along = off.dot(line);
        // The handle of a staff is as long as this.
        let long = if staff { 0.48 } else { 0.2 };
        (off - line * along).length() < 0.06 && along.abs() < long && {
            let same = left.transform_vector3(way).normalize_or_zero().dot(line);
            (if staff { same.abs() } else { same }) > 0.3
        }
    }
}

#[derive(Clone)]
struct Task {
    body: usize,
    game: Game,
    source: String,
    name: String,
    kind: Kind,
    clip: Work,
    without: Vec<Step>,
    /// The weapons are where they hit, as in a cut in the game.
    hits: bool,
}

#[derive(Clone)]
enum Work {
    Kotor(AnimationIr),
    /// The number of the sequence in `animation.cfg`.
    Academy(usize),
    /// A clip of another skeleton, and that skeleton in every frame of it.
    Modern(AnimationIr, anim_retarget::Clip),
}

impl Task {
    fn from(&self) -> &str {
        if matches!(self.clip, Work::Modern(..)) {
            "modern"
        } else {
            self.game.key()
        }
    }
}

/// Sixty moments each second, and half as many in a long clip.
fn steps(length: f32) -> (usize, f32) {
    let rate = if length > 12.0 { 30.0 } else { 60.0 };
    let count = (length * rate).floor() as usize + 1;
    (count, 1.0 / rate)
}

/// The weapons of a clip, by hand.
fn armed<'a>(weapons: &'a BTreeMap<&'static str, Weapon>, held: Held) -> [Option<&'a Weapon>; 2] {
    let mut hands = [None, None];
    if let Some(weapon) = held.model().and_then(|name| weapons.get(name)) {
        for side in held.hands() {
            hands[side.index()] = Some(weapon);
        }
    }
    hands
}

/// Everything that the clips are played on, and the clips.
struct Stage {
    tested: Vec<Tested>,
    weapons: BTreeMap<&'static str, Weapon>,
    academy: Option<(Academy, Subject)>,
    tasks: Vec<Task>,
}

fn stage(
    discovery: &Discovery,
    order: &Order,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Stage, String> {
    let mut installs: BTreeMap<&'static str, Install> = BTreeMap::new();
    for game in [Game::Kotor1, Game::Kotor2] {
        let wanted = order.games.iter().any(|g| g == game.key());
        if wanted || game == Game::Kotor1 {
            installs.insert(game.key(), Install::open(discovery, game, &order.mods)?);
        }
    }
    let first = &installs[Game::Kotor1.key()];
    let weapons: BTreeMap<&'static str, Weapon> = Held::ARMED
        .iter()
        .filter_map(|held| held.model())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(|name| Weapon::load(first, name).map(|w| (name, w)))
        .collect::<Result<_, _>>()?;
    let wanted = |name: &str| {
        let low = name.to_ascii_lowercase();
        // `run=` is the clip `run` alone, `run` every clip with it in its name.
        let fits = |w: &str| {
            w.strip_suffix('=')
                .map_or_else(|| low.contains(w), |w| low == w)
        };
        order.only.is_empty() || order.only.iter().any(|w| fits(&w.to_ascii_lowercase()))
    };

    let mut tested = Vec::new();
    let mut tasks = Vec::new();
    for (index, body) in order.bodies.iter().enumerate() {
        let ir = first.need(&body.model)?;
        let own = first.clips(&ir)?;
        let mut one = Tested::new(first, body, &own)?;
        if !order.raw
            && let Some(kit) = kit(&ir, &own)
        {
            one.fit = Some(Fit::new(kit, &weapons));
        }
        tested.push(one);
        for (key, install) in &installs {
            if !order.games.iter().any(|g| g == key) {
                continue;
            }
            let clips = if install.game == Game::Kotor1 {
                own.clone()
            } else {
                install.clips(&install.need(&body.model)?)?
            };
            for (name, (source, clip)) in clips {
                if wanted(&name) {
                    tasks.push(Task {
                        body: index,
                        game: install.game,
                        source,
                        kind: clips::kotor(&name),
                        name,
                        clip: Work::Kotor(clip),
                        without: order.without.clone(),
                        hits: order.hits,
                    });
                }
            }
        }
    }
    if order.scenes {
        for (key, install) in &installs {
            if order.games.iter().any(|g| g == key) {
                for (source, clip) in scene_clips(install)? {
                    if !wanted(&clip.name) && !wanted(&source) {
                        continue;
                    }
                    for body in 0..tested.len() {
                        let mut kind = clips::kotor(&clip.name);
                        kind.group = Group::Cutscene;
                        kind.staged = clips::staged(&source);
                        tasks.push(Task {
                            body,
                            game: install.game,
                            source: source.clone(),
                            name: clip.name.clone(),
                            kind,
                            clip: Work::Kotor(clip.clone()),
                            without: order.without.clone(),
                            hits: order.hits,
                        });
                    }
                }
            }
        }
    }
    if let Some(list) = &order.modern {
        for (index, body) in tested.iter().enumerate() {
            for (kind, own, clip) in modern_clips(first, &body.body, list, &wanted, tell)? {
                tasks.push(Task {
                    body: index,
                    game: Game::Kotor1,
                    source: "modern".into(),
                    name: own.name.clone(),
                    kind,
                    clip: Work::Modern(clip, own),
                    without: order.without.clone(),
                    hits: order.hits,
                });
            }
        }
    }
    let academy = if order.games.iter().any(|g| g == "ja") {
        Some(Academy::open(discovery)?)
    } else {
        None
    };
    let kyle = academy.as_ref().map(Academy::subject);
    if let Some(academy) = &academy {
        for (index, sequence) in academy.config.sequences.iter().enumerate() {
            let plain = sequence.frame_count > 0
                && sequence.name != "ROOT"
                && !sequence.name.starts_with("FACE")
                && wanted(&sequence.name);
            if plain {
                for body in 0..tested.len() {
                    tasks.push(Task {
                        body,
                        game: Game::JediAcademy,
                        source: "_humanoid".into(),
                        name: sequence.name.clone(),
                        kind: clips::jedi_academy(&sequence.name, sequence.loop_frame == 0),
                        clip: Work::Academy(index),
                        without: order.without.clone(),
                        hits: order.hits,
                    });
                }
            }
        }
    }
    for body in &tested {
        tell(&format!("{}: {}", body.body.name, body.subject.told()));
        tell(&format!("{}: {}", body.body.original, body.original.told()));
    }
    if let Some(kyle) = &kyle {
        tell(&format!("kyle: {}", kyle.told()));
    }
    tell(&format!("{} clips to measure", tasks.len()));

    Ok(Stage {
        tested,
        weapons,
        academy: academy.zip(kyle),
        tasks,
    })
}

pub fn run(
    discovery: &Discovery,
    order: &Order,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<Record>, String> {
    let stage = stage(discovery, order, tell)?;
    Ok(each(&stage, order.jobs, tell, &|task, posed| {
        measured(&stage, task, posed)
    }))
}

/// What the body does at each moment. The second hand on a pistol lies on the
/// shooting hand, so it is measured against both together.
fn moments(body: &Tested, task: &Task, played: &Played, posed: &mut Vec<Vec3>) -> Vec<Moment> {
    played
        .now
        .iter()
        .enumerate()
        .map(|(i, nodes)| {
            let mut moment = body.subject.moment(nodes, played.hands, &[], posed);
            if task.kind.held == Held::Pistol
                && checks::both(&played.original, played.second.as_deref(), i)
            {
                body.subject.pistol(&mut moment, posed);
            }
            moment
        })
        .collect()
}

fn measured(stage: &Stage, task: &Task, posed: &mut Vec<Vec3>) -> Option<Record> {
    let body = &stage.tested[task.body];
    let played = played(stage, task, posed)?;
    let now = moments(body, task, &played, posed);
    let facts = played.facts(stage, task);
    let measured = measure(&Pair {
        facts: &facts,
        kind: task.kind,
        step: played.step,
        body: &now,
        original: &played.original,
        second_held: played.second.as_deref(),
        ring_name: &|i| body.subject.ring_name(i).to_string(),
        place_name: &|i| body.subject.place_name(i),
        part_name: &|i| body.subject.part_name(i),
        arm_name: &|i| body.subject.arm_name(i),
    });
    Some(record(
        body,
        task,
        played.length,
        measured,
        facts.stretched.0,
    ))
}

/// The moments round the worst one of `check` in each clip: how high the
/// lowest points are, how deep the arms and the weapon are in the body, and how
/// far each limb swings and rolls in every sixtieth of a second, on the body
/// and on the original.
pub fn trace(
    discovery: &Discovery,
    order: &Order,
    check: Check,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<String>, String> {
    const LIMBS: [(&str, usize, usize); 8] = [
        ("l upper arm", 3, 4),
        ("l forearm", 4, 5),
        ("r upper arm", 6, 7),
        ("r forearm", 7, 8),
        ("l thigh", 9, 10),
        ("l shin", 10, 11),
        ("r thigh", 12, 13),
        ("r shin", 13, 14),
    ];
    let stage = stage(discovery, order, tell)?;
    let one = |task: &Task, posed: &mut Vec<Vec3>| {
        let body = &stage.tested[task.body];
        let record = measured(&stage, task, posed)?;
        let worst = record.found.iter().find(|f| f.check == check)?;
        let played = played(&stage, task, posed)?;
        let now = moments(body, task, &played, posed);
        let mut text = format!(
            "{} {} {} at {:.2} s {}\n",
            record.body,
            record.clip,
            check.told(worst.value),
            worst.at,
            worst.what
        );
        let at = (worst.at / played.step).round() as usize;
        let turned = |m: &[Moment], i: usize, (joint, next): (usize, usize)| {
            let (a, b) = (&m[i - 1].joints, &m[i].joints);
            let turn = b[joint].1 * a[joint].1.inverse();
            let along = |j: &[(Vec3, Quat)]| (j[next].0 - j[joint].0).normalize_or(Vec3::Z);
            let swing = Quat::from_rotation_arc(along(a), along(b));
            let share = played.step * 60.0;
            [swing, swing.inverse() * turn]
                .map(|q| q.angle_between(Quat::IDENTITY).to_degrees() / share)
        };
        for i in at.saturating_sub(7).max(1)..(at + 8).min(now.len()) {
            text += &format!(
                "  {:.3}{} low {:5.1} ({:5.1})",
                i as f32 * played.step,
                if i == at { "*" } else { " " },
                now[i].low * 100.0,
                played.original[i].low * 100.0
            );
            for (s, name) in ["l", "r"].into_iter().enumerate() {
                text += &format!(
                    " | {name} arm in the body {:4.1} ({:4.1})",
                    now[i].arm_in[s] * 100.0,
                    played.original[i].arm_in[s] * 100.0
                );
            }
            text += &format!(
                " | weapon in the body {:4.1} ({:4.1})",
                now[i].weapon_in * 100.0,
                played.original[i].weapon_in * 100.0
            );
            for (name, joint, next) in LIMBS {
                if !worst.what.is_empty() && !name.starts_with(&worst.what[..1]) {
                    continue;
                }
                let [swing, roll] = turned(&now, i, (joint, next));
                let [own_swing, own_roll] = turned(&played.original, i, (joint, next));
                text += &format!(
                    " | {name} swing {swing:3.0} ({own_swing:3.0}) roll {roll:3.0} ({own_roll:3.0})"
                );
            }
            text.push('\n');
        }
        Some(text)
    };
    Ok(each(&stage, order.jobs, tell, &one))
}

/// Which correction makes a clip fail `check`: a line for each clip that
/// fails, with its value, the value without each correction, and the value
/// without any.
pub fn why(
    discovery: &Discovery,
    order: &Order,
    check: Check,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<String>, String> {
    let mut stage = stage(discovery, order, tell)?;
    let mut trials = vec![order.without.clone()];
    trials.extend(
        Step::ALL
            .iter()
            .map(|&step| [order.without.as_slice(), &[step]].concat()),
    );
    trials.push(Step::ALL.to_vec());
    stage.tasks = (stage.tasks.into_iter())
        .flat_map(|task| {
            let of = |without: &Vec<Step>| Task {
                without: without.clone(),
                ..task.clone()
            };
            trials.iter().map(of).collect::<Vec<_>>()
        })
        .collect();
    let tried = each(&stage, order.jobs, tell, &|task, posed| {
        Some((measured(&stage, task, posed)?, task.without.len()))
    });
    let mut rows: Vec<(f32, String)> = (tried.chunks(trials.len()))
        .filter_map(|tried| {
            let found = |r: &Record| r.found.iter().find(|f| f.check == check).cloned();
            let (first, _) = tried.first()?;
            let worst = found(first).filter(|f| !f.passes())?;
            let names = [
                "as it is",
                "no feet",
                "no hold",
                "no arms",
                "no second",
                "no elbows",
                "no rolls",
                "none",
            ];
            let values: Vec<String> = (tried.iter().zip(names))
                .map(|((r, _), name)| {
                    format!(
                        "{name} {}",
                        found(r).map_or("-".into(), |f| check.told(f.value))
                    )
                })
                .collect();
            let row = format!(
                "{} {} at {:.2} s {}: {}",
                first.body,
                first.clip,
                worst.at,
                worst.what,
                values.join(" | ")
            );
            Some((worst.value, row))
        })
        .collect();
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

/// How far each correction moves the blades while they hit: the hilt and the
/// tip of a blade of 95 cm, in centimetres. The last column leaves out all
/// corrections of the hands.
pub fn strays(
    discovery: &Discovery,
    order: &Order,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<String>, String> {
    let stage = stage(discovery, order, tell)?;
    let one = |task: &Task, posed: &mut Vec<Vec3>| {
        let body = &stage.tested[task.body];
        let arms = &body.fit.as_ref()?.kit.physique.arms;
        let mut with = |without: &[Step]| {
            let task = Task {
                without: [order.without.as_slice(), without].concat(),
                hits: true,
                ..task.clone()
            };
            Some(played(&stage, &task, posed)?.now)
        };
        let clip = with(&Step::ALL)?;
        let mut texts = Vec::new();
        let mut first = 0.0;
        for without in std::iter::once(None).chain(Step::ALL.map(Some)) {
            let now = with(without.as_slice())?;
            let mut most = (0.0f32, 0.0f32, 0);
            for (i, (now, clip)) in now.iter().zip(&clip).enumerate() {
                for side in task.kind.held.hands() {
                    let node = arms[side.index()].weapon;
                    let off = |p: Vec3| {
                        now[node]
                            .transform_point3(p)
                            .distance(clip[node].transform_point3(p))
                            * 100.0
                    };
                    let (hilt, tip) = (off(Vec3::ZERO), off(Vec3::Z * 0.95));
                    if tip.max(hilt) > most.0.max(most.1) {
                        most = (hilt, tip, i);
                    }
                }
            }
            if without.is_none() {
                first = most.0.max(most.1);
                texts.push(format!("at frame {}", most.2));
            }
            texts.push(format!(
                "{} {:.1}/{:.1}",
                without.map_or("all".into(), |s| format!("no {s:?}")),
                most.0,
                most.1
            ));
        }
        let name = format!("{} {} {}", task.from(), task.name, body.body.name);
        Some((first, format!("{name}: {}", texts.join(" | "))))
    };
    let mut rows = each(&stage, order.jobs, tell, &one);
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

/// The clips in which a camera sees the skin or the clothes from their
/// inside, the largest open place first. Each clip is looked at in `count`
/// moments from six sides.
pub fn holes(
    discovery: &Discovery,
    order: &Order,
    count: usize,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<String>, String> {
    let stage = stage(discovery, order, tell)?;
    let one = |task: &Task, posed: &mut Vec<Vec3>| {
        let body = &stage.tested[task.body];
        let figure = &body.subject.figure;
        let looked = body.subject.looked.as_ref()?;
        let played = played(&stage, task, posed)?;
        let last = played.now.len() - 1;
        let mut most = (crate::holes::Hole::default(), 0);
        for look in 0..count {
            let at = last * look / (count - 1).max(1);
            figure.skin(&played.now[at], posed);
            let hole = crate::holes::largest(looked, &played.now[at], posed);
            if hole.area > most.0.area {
                most = (hole, at);
            }
        }
        let (hole, at) = most;
        let text = format!(
            "{:6.1} cm² {} {} {} at {:.3} s from the {} {}",
            hole.area,
            task.from(),
            body.body.name,
            task.name,
            at as f32 * played.step,
            crate::holes::VIEWS[hole.view].0,
            body.subject.place_name(hole.point),
        );
        Some((hole.area, text))
    };
    let mut rows = each(&stage, order.jobs, tell, &one);
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

/// The points of the skin that stand out of it as corners while the body
/// moves, the worst first: how far in the clip that is worst for each, where
/// it lies, and the bones it follows. Each clip is looked at in `count`
/// moments.
pub fn corners(
    discovery: &Discovery,
    order: &Order,
    count: usize,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<String>, String> {
    let stage = stage(discovery, order, tell)?;
    let skins: Vec<crate::corners::Skin> = (stage.tested.iter())
        .map(|body| {
            let figure = &body.subject.figure;
            let mut rest = Vec::new();
            figure.skin(&figure.rest_nodes(), &mut rest);
            crate::corners::Skin::new(figure, &rest)
        })
        .collect();
    let one = |task: &Task, posed: &mut Vec<Vec3>| {
        let figure = &stage.tested[task.body].subject.figure;
        let skin = &skins[task.body];
        let played = played(&stage, task, posed)?;
        let last = played.now.len() - 1;
        let mut most = vec![(0.0f32, 0.0f32); skin.first.len()];
        for look in 0..count {
            let at = last * look / (count - 1).max(1);
            figure.skin(&played.now[at], posed);
            for (most, corner) in most.iter_mut().zip(skin.corners(posed)) {
                if corner.abs() > most.0.abs() {
                    *most = (corner, at as f32 * played.step);
                }
            }
        }
        Some((task.body, format!("{} {}", task.from(), task.name), most))
    };
    let clips = each(&stage, order.jobs, tell, &one);
    let mut rows = Vec::new();
    for (number, (body, skin)) in stage.tested.iter().zip(&skins).enumerate() {
        let subject = &body.subject;
        let clips: Vec<_> = clips.iter().filter(|c| c.0 == number).collect();
        for (i, &point) in skin.first.iter().enumerate() {
            let Some(clip) =
                (clips.iter()).max_by(|a, b| a.2[i].0.abs().total_cmp(&b.2[i].0.abs()))
            else {
                continue;
            };
            let (corner, at) = clip.2[i];
            let often = (clips.iter()).filter(|c| c.2[i].0.abs() > 0.003).count();
            if corner.abs() < 0.002 {
                continue;
            }
            let bones: Vec<String> = (subject.figure.carriers(point as usize))
                .map(|(node, weight, _)| {
                    format!("{} {weight:.2}", subject.figure.ir.nodes[node].name)
                })
                .collect();
            let text = format!(
                "{:6.1} mm {} {} at {at:.3} s, over 3 mm in {often} of {} clips, {}: {}",
                corner * 1000.0,
                body.body.name,
                clip.1,
                clips.len(),
                subject.part_name(point as usize),
                bones.join(", ")
            );
            rows.push((corner.abs(), text));
        }
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    Ok(rows.into_iter().map(|(_, row)| row).collect())
}

/// Runs `one` for every clip on several threads, and gives the results in
/// the clips' order.
fn each<T: Send>(
    stage: &Stage,
    jobs: usize,
    tell: &(dyn Fn(&str) + Sync),
    one: &(dyn Fn(&Task, &mut Vec<Vec3>) -> Option<T> + Sync),
) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, T)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..jobs.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    let mut posed = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(task) = stage.tasks.get(at) else {
                            return mine;
                        };
                        if at % 500 == 499 {
                            tell(&format!("{} of {}", at + 1, stage.tasks.len()));
                        }
                        if let Some(result) = one(task, &mut posed) {
                            mine.push((at, result));
                        }
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| {
                w.join()
                    .unwrap_or_else(|failure| std::panic::resume_unwind(failure))
            })
            .collect()
    });
    done.sort_by_key(|(at, _)| *at);
    done.into_iter().map(|(_, result)| result).collect()
}

/// Draws a sheet of every clip into `folder`: one row for each side it is
/// seen from, one column for each of `count` times. The last row is the
/// original.
pub fn film(
    discovery: &Discovery,
    order: &Order,
    (folder, count): (&std::path::Path, usize),
    (tall, looks): (f32, &str),
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<String>, String> {
    let mut stage = stage(discovery, order, tell)?;
    // `KJK_MOMENTS=<file>` shows only the moments of that file. Each line is
    // `game:source:clip:body:seconds`, as in `ja:_humanoid:BOTH_ROLL_F:man:0.3`.
    let moments = match std::env::var("KJK_MOMENTS") {
        Ok(file) => Some(std::fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?),
        Err(_) => None,
    };
    let named = |stage: &Stage, task: &Task| -> Vec<f32> {
        let name = &stage.tested[task.body].body.name;
        let start = format!("{}:{}:{}:{name}:", task.from(), task.source, task.name);
        (moments.iter().flat_map(|text| text.lines()))
            .filter_map(|line| line.trim().strip_prefix(start.as_str())?.parse().ok())
            .collect()
    };
    if moments.is_some() {
        let tasks = std::mem::take(&mut stage.tasks);
        stage.tasks = (tasks.into_iter())
            .filter(|task| !named(&stage, task).is_empty())
            .collect();
    }
    // `KJK_PICTURE=1000` makes each picture 1000 pixels high.
    let high = std::env::var("KJK_PICTURE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(420usize);
    let one = |task: &Task, posed: &mut Vec<Vec3>| {
        let body = &stage.tested[task.body];
        let played = played(&stage, task, posed)?;
        // Front, side and back, or the three of `KJK_SIDES=x,y,z;x,y,z;x,y,z`.
        let mut sides = [
            Vec3::new(0.35, 1.0, 0.12),
            Vec3::new(1.0, 0.05, 0.05),
            Vec3::new(-0.35, -1.0, 0.12),
        ];
        if let Ok(own) = std::env::var("KJK_SIDES") {
            for (side, own) in sides.iter_mut().zip(own.split(';')) {
                let axes: Vec<f32> = own.split(',').filter_map(|v| v.parse().ok()).collect();
                if let [x, y, z] = axes[..] {
                    *side = Vec3::new(x, y, z);
                }
            }
        }
        let wide = (high as f32 * 0.8) as usize;
        let seconds = named(&stage, task);
        let count = if seconds.is_empty() {
            count
        } else {
            seconds.len()
        };
        // A modern clip's own skeleton has a row for itself.
        let modern = matches!(task.clip, Work::Modern(..));
        let mut sheet = Canvas::new(wide * count, high * (4 + usize::from(modern)));
        let last = played.now.len() - 1;
        for column in 0..count {
            // One picture shows the middle of the clip, or the moment that
            // `KJK_AT=<seconds>` names.
            let own = std::env::var("KJK_AT").ok();
            let own = own.and_then(|t| t.parse::<f32>().ok());
            let at = match seconds.get(column).copied().or(own.filter(|_| count == 1)) {
                Some(seconds) => ((seconds / played.step).round() as usize).min(last),
                None if count > 1 => last * column / (count - 1),
                None => last / 2,
            };
            let nodes = &played.now[at];
            // `grip:rhand` looks at a weapon from its own sides.
            let (looks, own) = looks
                .strip_prefix("grip:")
                .map_or((looks, false), |node| (node, true));
            let turned = |figure: &Figure, nodes: &[Affine3A], way: Vec3| {
                let node = figure.node(looks).filter(|_| own);
                node.map_or(way, |n| {
                    nodes[n].transform_vector3(Vec3::new(way.y, way.x, way.z))
                })
            };
            // What the camera looks at.
            let look = match looks {
                "body" => {
                    let hips = body
                        .subject
                        .figure
                        .node("pelvis_g")
                        .map_or(Vec3::Z, |n| nodes[n].translation.into());
                    Vec3::new(hips.x, hips.y, (hips.z * 0.95).max(0.45))
                }
                node => body
                    .subject
                    .figure
                    .node(node)
                    .map_or(Vec3::Z, |n| nodes[n].translation.into()),
            };
            let mut one = |row: usize,
                           from: Vec3,
                           figure: &Figure,
                           nodes: &[Affine3A],
                           blades: &[(Side, [Vec3; 2])]| {
                let look = figure
                    .node(looks)
                    .filter(|_| own)
                    .map_or(look, |n| nodes[n].translation.into());
                let camera = Camera {
                    at: look,
                    from,
                    tall,
                };
                let mut canvas = Canvas::new(wide, high);
                let view = (0, wide);
                if !own {
                    canvas.floor(view, &camera, look);
                }
                canvas.figure(view, &camera, figure, nodes);
                for side in Side::BOTH {
                    let name = if side == Side::Left { "lhand" } else { "rhand" };
                    let (Some(weapon), Some(node)) =
                        (played.hands[side.index()], figure.node(name))
                    else {
                        continue;
                    };
                    canvas.solid(view, &camera, nodes[node], &weapon.triangles, METAL);
                    for blade in &weapon.blades {
                        canvas.line(
                            view,
                            &camera,
                            blade.map(|p| nodes[node].transform_point3(p)),
                            0.012,
                        );
                    }
                }
                for (_, blade) in blades {
                    canvas.line(view, &camera, *blade, 0.012);
                }
                sheet.paste(&canvas, (column * wide, row * high));
            };
            for (row, from) in sides.iter().enumerate() {
                one(
                    row,
                    turned(&body.subject.figure, nodes, *from),
                    &body.subject.figure,
                    nodes,
                    &[],
                );
            }
            let (original, axes) = match &task.clip {
                Work::Kotor(_) | Work::Modern(..) => (&body.original, Affine3A::IDENTITY),
                Work::Academy(_) => stage.academy.as_ref().map(|a| (&a.1, a.1.axes))?,
            };
            let was: Vec<Affine3A> = played.was[at].iter().map(|n| axes * *n).collect();
            let lines: &[_] = if modern { &[] } else { &played.lines[at] };
            one(
                3,
                turned(&original.figure, &was, sides[1]),
                &original.figure,
                &was,
                lines,
            );
            if modern {
                let camera = Camera {
                    at: look,
                    from: sides[1],
                    tall,
                };
                let mut canvas = Canvas::new(wide, high);
                canvas.floor((0, wide), &camera, look);
                for (_, line) in &played.lines[at] {
                    canvas.line((0, wide), &camera, *line, 0.012);
                }
                sheet.paste(&canvas, (column * wide, 4 * high));
            }
        }
        let game = task.from();
        // Several models have clips of the same name.
        let (clip, source) = (&task.name, &task.source);
        let path = folder.join(format!("{game}_{clip}_{}_{source}.png", body.body.name));
        match sheet.save(&path) {
            Ok(()) => Some(format!("{}", path.display())),
            Err(error) => {
                tell(&error);
                None
            }
        }
    };
    Ok(each(&stage, order.jobs, tell, &one))
}

/// A clip on the tested body and on its original, moment by moment.
struct Played<'a> {
    length: f32,
    step: f32,
    hands: [Option<&'a Weapon>; 2],
    now: Vec<Vec<Affine3A>>,
    was: Vec<Vec<Affine3A>>,
    original: Vec<Moment>,
    /// The original's own blades.
    lines: Vec<Vec<(Side, [Vec3; 2])>>,
    second: Option<Vec<bool>>,
}

impl Played<'_> {
    /// What the clip does on its original that no body can follow.
    fn facts(&self, stage: &Stage, task: &Task) -> Facts {
        let original = match (&task.clip, &stage.academy) {
            (Work::Academy(_), Some((_, kyle))) => kyle,
            _ => &stage.tested[task.body].original,
        };
        let weapon = |i: usize, side: Side| -> Option<InHand> {
            let hand = &self.original[i].joints[HANDS[side.index()]];
            if let Work::Academy(_) = task.clip {
                let line = self.lines[i].iter().find(|(s, _)| *s == side)?.1;
                return Some(InHand::line(hand, line));
            }
            self.hands[side.index()]?;
            Some(InHand::of(
                hand,
                &self.was[i][original.weapon_nodes[side.index()]?],
            ))
        };
        let weapons: Vec<_> = (0..self.original.len())
            .map(|i| Side::BOTH.map(|side| weapon(i, side)))
            .collect();
        let both = (0..self.original.len())
            .map(|i| checks::both(&self.original, self.second.as_deref(), i))
            .collect();
        let stance = match (&task.clip, &stage.academy) {
            (Work::Academy(_), Some((academy, kyle))) => {
                *(academy.stance).get_or_init(|| academy.stances(kyle))
            }
            _ => *(stage.tested[task.body].stances)
                .get(&task.kind.held.wield())
                .unwrap_or(&[None; 2]),
        };
        Facts::of(
            &self.original,
            &original.joints_at_rest(),
            (&weapons, stance),
            both,
            self.step,
        )
    }
}

fn played<'a>(stage: &'a Stage, task: &Task, posed: &mut Vec<Vec3>) -> Option<Played<'a>> {
    let body = &stage.tested[task.body];
    match &task.clip {
        Work::Kotor(clip) => Some(kotor(body, task, clip, &stage.weapons, posed)),
        Work::Modern(clip, own) => {
            let mut played = kotor(body, task, clip, &stage.weapons, posed);
            for (i, lines) in played.lines.iter_mut().enumerate() {
                let frame = (i as f32 * played.step / own.step.max(1e-4)).round() as usize;
                lines.extend(
                    own.own[frame.min(own.own.len() - 1)]
                        .iter()
                        .map(|l| (Side::Left, *l)),
                );
            }
            Some(played)
        }
        Work::Academy(index) => {
            let (academy, kyle) = stage.academy.as_ref()?;
            jedi(body, task, (academy, kyle, *index), &stage.weapons, posed)
        }
    }
}

fn record(
    body: &Tested,
    task: &Task,
    length: f32,
    (found, stride): (Vec<Found>, Option<f32>),
    stretched: f32,
) -> Record {
    let word = |value: &dyn erased::Word| value.word();
    Record {
        game: task.from().to_string(),
        source: task.source.clone(),
        clip: task.name.clone(),
        body: body.body.name.clone(),
        group: word(&task.kind.group),
        held: word(&task.kind.held),
        length,
        stride,
        air: task.kind.air,
        stretched,
        found,
    }
}

/// The name that serde gives a plain enum value.
pub(crate) mod erased {
    pub trait Word {
        fn word(&self) -> String;
    }

    impl<T: serde::Serialize> Word for T {
        fn word(&self) -> String {
            serde_json::to_value(self)
                .ok()
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or(String::new())
        }
    }
}

fn kotor<'a>(
    body: &Tested,
    task: &Task,
    clip: &AnimationIr,
    weapons: &'a BTreeMap<&'static str, Weapon>,
    posed: &mut Vec<Vec3>,
) -> Played<'a> {
    let (count, step) = steps(clip.length);
    let hands = armed(weapons, task.kind.held);
    let figure = &body.original.figure;
    let bound = clip.bind(&figure.ir);
    let was: Vec<Vec<Affine3A>> = (0..count)
        .map(|i| figure.nodes_at(clip, &bound, i as f32 * step))
        .collect();
    let original: Vec<Moment> = was
        .iter()
        .map(|nodes| body.original.moment(nodes, hands, &[], posed))
        .collect();
    Played {
        length: clip.length,
        step,
        hands,
        now: shown(body, clip, (task, count, step), (&original, 0.0, &[])),
        lines: vec![Vec::new(); count],
        was,
        original,
        second: None,
    }
}

/// The tested body in every moment of `clip`, corrected unless the audit
/// measures it raw.
fn shown(
    body: &Tested,
    clip: &AnimationIr,
    (task, count, step): (&Task, usize, f32),
    (original, own, keys): (&[Moment], f32, &[rig::OwnKey]),
) -> Vec<Vec<Affine3A>> {
    let ir = &body.subject.figure.ir;
    let bound = clip.bind(ir);
    let Some(fit) = &body.fit else {
        return (0..count)
            .map(|i| body.subject.figure.nodes_at(clip, &bound, i as f32 * step))
            .collect();
    };
    let kind = task.kind;
    let ground = checks::ground(original, step, kind.gait);
    let poses: Vec<Vec<Joint>> = (0..count)
        .map(|i| locals(ir, clip, &bound, i as f32 * step))
        .collect();
    fit.settled(
        (&poses, keys),
        (kind, step, ground),
        (own, if kind.air { 0.0 } else { 1.0 }),
        (&task.without, task.hits),
    )
}

fn jedi<'a>(
    body: &Tested,
    task: &Task,
    (academy, kyle, index): (&Academy, &Subject, usize),
    weapons: &'a BTreeMap<&'static str, Weapon>,
    posed: &mut Vec<Vec3>,
) -> Option<Played<'a>> {
    let sequence = &academy.config.sequences[index];
    let gla = academy.gla;
    let (cues, long) = asset_ja::chain(gla, &[(sequence, 0.0)])?;
    let long = long.max(40.0);
    let baked = asset_ja::g2::bake(gla, &cues, long, 10.0, &sequence.name);
    let held = task.kind.held;
    let blade = matches!(held, Held::Single | Held::Staff | Held::Dual);
    let way = academy.blades[usize::from(held == Held::Staff)];
    let ir: &ModelIr = &body.subject.figure.ir;
    let mut grips = Vec::new();
    if blade {
        for side in held.hands() {
            let bolt = academy.hands[side.index()].as_ref()?;
            let node = if *side == Side::Right {
                "rhand"
            } else {
                "lhand"
            };
            let grip = Grip::new(ir, gla, bolt, way.to_array(), node).ok()?;
            grips.push(if held == Held::Staff {
                grip.staff()
            } else {
                grip
            });
        }
    }
    let options = rig::Options {
        grips: grips.iter().collect(),
        off_bolt: academy.hands[0].clone(),
        hold: body.hold(held),
        ja_sole: academy.sole,
        ..rig::Options::default()
    };
    let clip = rig::retarget_with(ir, gla, &baked, &options);
    let length = long / 1000.0;
    let (count, step) = steps(length);
    let keys = rig::own_keys(ir, gla, &baked, &options).unwrap_or(Vec::new());
    let keys: Vec<rig::OwnKey> = (0..count)
        .filter_map(|i| {
            let at = i as f32 * step;
            let next = keys
                .partition_point(|key| key.time < at)
                .min(keys.len().saturating_sub(1));
            let (a, b) = (keys.get(next.saturating_sub(1))?, keys.get(next)?);
            let part = ((at - a.time) / (b.time - a.time).max(1e-6)).clamp(0.0, 1.0);
            Some(rig::OwnKey {
                time: at,
                soles: std::array::from_fn(|s| {
                    std::array::from_fn(|p| a.soles[s][p].lerp(b.soles[s][p], part))
                }),
                second: a.second.zip(b.second).map(|(a, b)| a + (b - a) * part),
                fingers: a.fingers.zip(b.fingers).map(|(a, b)| {
                    std::array::from_fn(|side| {
                        std::array::from_fn(|finger| {
                            std::array::from_fn(|joint| {
                                let [a, b] = [a, b].map(|f| f[side][finger][joint]);
                                a + (b - a) * part
                            })
                        })
                    })
                }),
            })
        })
        .collect();
    let hands = armed(weapons, held);
    let own = baked.bind(&kyle.figure.ir);
    let was: Vec<Vec<Affine3A>> = (0..count)
        .map(|i| kyle.figure.nodes_at(&baked, &own, i as f32 * step))
        .collect();
    let lines: Vec<Vec<(Side, [Vec3; 2])>> = (was.iter())
        .map(|nodes| {
            let mut lines = Vec::new();
            for side in held.hands().iter().filter(|_| blade) {
                if let Some(line) = academy.blade(kyle.axes, nodes, *side, way) {
                    lines.push((*side, line));
                    if held == Held::Staff {
                        let from = line[0] - (line[1] - line[0]).normalize_or_zero() * 0.2;
                        lines.push((*side, [from, from + (line[0] - line[1])]));
                    }
                }
            }
            lines
        })
        .collect();
    let second = (was.iter())
        .map(|nodes| {
            matches!(held, Held::Single | Held::Staff)
                && academy.second_on(nodes, way, held == Held::Staff)
        })
        .collect();
    let original: Vec<Moment> = (was.iter().zip(&lines))
        .map(|(nodes, lines)| kyle.moment(nodes, [None, None], lines, posed))
        .collect();
    Some(Played {
        length,
        step,
        hands,
        now: shown(body, &clip, (task, count, step), (&original, 1.0, &keys)),
        was,
        original,
        lines,
        second: Some(second),
    })
}

/// The clips of the humanoid models that no body reaches through its
/// supermodels: the actors of the cutscenes and single characters.
fn scene_clips(install: &Install) -> Result<Vec<(String, AnimationIr)>, String> {
    let chain = [
        "s_male01",
        "s_male02",
        "s_female01",
        "s_female02",
        "s_female03",
    ];
    let mut found = Vec::new();
    for name in install.resolver.names(fmt_odyssey::ResType::MDL) {
        // Creatures, hats and the menus have skeletons of their own.
        let own = name.starts_with("c_") || name.starts_with("h_") || name.contains("mainmenu");
        if own || chain.contains(&name.as_str()) || name == "3dgui" {
            continue;
        }
        let Ok(Some(ir)) = install.model(&name) else {
            continue;
        };
        if humanoid(&ir) {
            found.extend(ir.animations.into_iter().map(|clip| (name.clone(), clip)));
        }
    }
    Ok(found)
}

/// The clips of a list on the retail body that `body` is measured against,
/// written into a model and read from it again, as the game gets them.
fn modern_clips(
    install: &Install,
    body: &Body,
    list: &std::path::Path,
    wanted: &dyn Fn(&str) -> bool,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<(Kind, anim_retarget::Clip, AnimationIr)>, String> {
    use anim_retarget::write;
    let folder = list.parent().unwrap_or(std::path::Path::new("."));
    let target = crate::tool::target(install, body)?;
    let mut made = Vec::new();
    for entry in crate::tool::listed(list)?
        .into_iter()
        .filter(|e| wanted(&e.name))
    {
        let kind = clips::modern(&entry).map_err(|e| format!("{}: {e}", entry.name))?;
        let open =
            |file: &str| std::fs::read(folder.join(file)).map_err(|e| format!("{file}: {e}"));
        match anim_retarget::make(&entry, &open, &target) {
            Ok(clip) => {
                if clip.mended > 0 {
                    tell(&format!(
                        "{}: a foot was turned round in {} frames",
                        entry.name, clip.mended
                    ));
                }
                made.push((kind, clip));
            }
            Err(error) => tell(&format!("left out {}: {error}", entry.name)),
        }
    }
    let model = crate::tool::raw(install, &body.original)?;
    let clips: Vec<_> = made.iter().map(|(_, clip)| clip.clone()).collect();
    let game = fmt_odyssey::mdl_write::GameTarget::Kotor1;
    let (mdl, mdx) = write::write("kjk_modern", None, &model, &clips, game)?;
    let written = fmt_odyssey::mdl::Model::parse(&mdl, &mdx).map_err(|e| e.to_string())?;
    let written = ModelIr::from_model(&written).animations;
    Ok(made
        .into_iter()
        .zip(written)
        .map(|((kind, clip), written)| (kind, clip, written))
        .collect())
}

/// How much each clip changes the length of the original's bones at most, as a
/// share of it, and which bone.
pub fn stretched(
    discovery: &Discovery,
    order: &Order,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<String>, String> {
    let mut stage = stage(discovery, order, tell)?;
    for task in &mut stage.tasks {
        task.without = Step::ALL.to_vec();
    }
    let one = |task: &Task, posed: &mut Vec<Vec3>| {
        let facts = played(&stage, task, posed)?.facts(&stage, task);
        let (share, joint) = facts.stretched;
        Some(format!(
            "{:.3} {} {:28} {:14} {:6} {}",
            share,
            task.from(),
            task.name,
            task.source,
            stage.tested[task.body].body.name,
            facts::plain(crate::subject::JOINTS[joint].0)
        ))
    };
    Ok(each(&stage, order.jobs, tell, &one))
}

/// How far the bare hands are closed in each clip: the bends of the four
/// fingers and of the thumb, in degrees.
pub fn bends(
    discovery: &Discovery,
    order: &Order,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<String>, String> {
    let stage = stage(discovery, order, tell)?;
    let one = |task: &Task, posed: &mut Vec<Vec3>| {
        let body = &stage.tested[task.body];
        let physique = &body.fit.as_ref()?.kit.physique;
        let skeleton = &physique.skeleton;
        let played = played(&stage, task, posed)?;
        let mut text = format!(
            "{} {:28} {:6} {:9}",
            task.from(),
            task.name,
            body.body.name,
            format!("{:?}", task.kind.held)
        );
        for (side, arm) in physique.arms.iter().enumerate() {
            let mut sums: Vec<f32> = Vec::new();
            let mut thumb = [0.0f32; 3];
            let mut mean = [0.0f32; 3];
            for nodes in &played.now {
                let turn = |node: usize| nodes[node].to_scale_rotation_translation().1;
                let all: Vec<_> = (arm.fingers.iter())
                    .map(|f| {
                        let [a, b] = f.joints;
                        let first = turn(arm.hand).inverse() * turn(a);
                        f.angles(skeleton, [first, turn(a).inverse() * turn(b)])
                    })
                    .collect();
                sums.push(all[1..].iter().map(|a| a[0] + a[1]).sum::<f32>() / 4.0);
                for k in 0..3 {
                    thumb[k] += all[0][k].to_degrees() / played.now.len() as f32;
                    mean[k] += all[1..].iter().map(|a| a[k]).sum::<f32>().to_degrees()
                        / (4 * played.now.len()) as f32;
                }
            }
            sums.sort_by(f32::total_cmp);
            let at = |share: f32| sums[((sums.len() - 1) as f32 * share) as usize].to_degrees();
            text += &format!(
                " | {} {:.0}/{:.0}/{:.0} knuckle {:.0} middle {:.0} spread {:.0} thumb {:.0} {:.0} {:.0}",
                ["left", "right"][side],
                at(0.0),
                at(0.5),
                at(1.0),
                mean[0],
                mean[1],
                mean[2],
                thumb[0],
                thumb[1],
                thumb[2]
            );
        }
        Some(text)
    };
    Ok(each(&stage, order.jobs, tell, &one))
}

/// How far the forearms and the hands twist at most in every clip: a line
/// each, with the twist at the elbow, the one at the wrist, their sum and the
/// time.
pub fn twists(
    discovery: &Discovery,
    order: &Order,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<Vec<String>, String> {
    let stage = stage(discovery, order, tell)?;
    let one = |task: &Task, posed: &mut Vec<Vec3>| {
        let body = &stage.tested[task.body];
        let played = played(&stage, task, posed)?;
        let skeleton = body_motion::pose::Skeleton::of(&body.subject.figure.ir);
        let drive = body_motion::drive::Drive::of(&skeleton)?;
        let mut most = [(0.0f32, [0.0f32; 2], 0usize); 2];
        let mut last = [0.0f32; 2];
        let mut passed = [0; 2];
        for (i, nodes) in played.now.iter().enumerate() {
            let turn = |node: usize| nodes[node].to_scale_rotation_translation().1;
            for (side, twist) in drive.twists(&turn).into_iter().enumerate() {
                let sum = body_motion::drive::around(twist[0] + twist[1]).to_degrees();
                if sum.abs() > most[side].0.abs() {
                    most[side] = (sum, twist.map(f32::to_degrees), i);
                }
                if (sum - last[side]).abs() > 180.0 {
                    passed[side] += 1;
                }
                last[side] = sum;
            }
        }
        // Jedi Academy's own wrist at the same time.
        let academy = stage
            .academy
            .as_ref()
            .filter(|_| matches!(task.clip, Work::Academy(_)));
        let own = |side: usize, at: usize| -> f32 {
            let Some((academy, _)) = academy else {
                return 0.0;
            };
            let bone = |name: &str| {
                let name = format!("{}{name}", ["l", "r"][side]);
                academy
                    .gla
                    .bones
                    .iter()
                    .position(|b| b.name.eq_ignore_ascii_case(&name))
            };
            let (Some(fore), Some(hand)) = (bone("radius"), bone("hand")) else {
                return 0.0;
            };
            let base = |b: usize| {
                let m = &academy.gla.bones[b].base_pose;
                Vec3::new(m[0][3], m[1][3], m[2][3])
            };
            let turn = |b: usize| played.was[at][b + 1].to_scale_rotation_translation().1;
            let along = (base(hand) - base(fore)).normalize_or(Vec3::X);
            body_motion::drive::split(turn(fore).inverse() * turn(hand), along)
                .1
                .to_degrees()
        };
        let told = |side: usize| {
            let (sum, [elbow, wrist], at) = most[side];
            let own = own(side, at);
            format!(
                "{sum:6.0} = {elbow:5.0} + {wrist:5.0} (JA {own:5.0}) at {:.2}",
                at as f32 * played.step
            )
        };
        Some(format!(
            "{} {:28} {:6} {:12} left {}   right {}   passes {passed:?}",
            task.from(),
            task.name,
            body.body.name,
            format!("{:?}", task.kind.held),
            told(0),
            told(1)
        ))
    };
    Ok(each(&stage, order.jobs, tell, &one))
}

/// How far the joints turn in the clips: the spread as text, and the
/// skeleton in some moments of every clip.
pub fn turns(
    discovery: &Discovery,
    order: &Order,
    tell: &(dyn Fn(&str) + Sync),
) -> Result<(String, crate::turns::Poses), String> {
    use crate::turns::{Poses, places, spread, turns};
    let stage = stage(discovery, order, tell)?;
    let one = |task: &Task, posed: &mut Vec<Vec3>| {
        let body = &stage.tested[task.body];
        let figure = &body.subject.figure;
        let played = played(&stage, task, posed)?;
        let rest = figure.rest_nodes();
        let every = (0.1 / played.step) as usize;
        Some(
            (played.now.iter().step_by(every.max(1)))
                .map(|nodes| (turns(figure, &rest, nodes), places(figure, nodes)))
                .collect::<Vec<_>>(),
        )
    };
    let (found, moments): (Vec<_>, Vec<_>) = each(&stage, order.jobs, tell, &one)
        .into_iter()
        .flatten()
        .unzip();
    let figure = &stage.tested[0].subject.figure;
    let poses = Poses {
        names: crate::turns::bones(figure)
            .into_iter()
            .map(|n| n.0)
            .collect(),
        rest: places(figure, &figure.rest_nodes()),
        binds: (crate::turns::bones(figure).into_iter())
            .map(|(_, i)| crate::turns::bind(figure, i).map(|m| m.to_cols_array()))
            .collect(),
        moments,
    };
    Ok((spread(&found.concat()), poses))
}
