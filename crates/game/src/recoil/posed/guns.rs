//! Every K1 gun raised on a body, a man's and a woman's: how near the head
//! comes to the gun, where the stock sits in the shoulder, where each hand
//! stands, and where the barrel points. The pose is tuned on the blaster
//! rifle, and these checks hold every other gun to it.
//!
//! Every gun held in both hands is also carried at the low ready on each
//! body, as a body seen from outside carries it (`each_gun_carried`). And
//! the middle of each gun's barrel tip is measured against its muzzle hook
//! (`barrel_tips`).

use super::*;

/// The guns measured: a name, the K1 model, its `baseitems.2da` row, and
/// how it is held. Every two-handed gun model of a different shape is here
/// (models whose files are the same size share their shape and differ only
/// in their texture), and each pistol at its base item's model variation 1.
/// The blaster carbine `w_blstrcrbn_005` is the one with the orange
/// magazine and the scope (items `g_w_blstrcrbn005` to `009`).
const GUNS: [(&str, &str, u16, Wield); 24] = [
    ("blaster-rifle", "w_blstrrfl_001", 77, Wield::Rifle),
    ("blaster-rifle-3", "w_blstrrfl_003", 77, Wield::Rifle),
    ("blaster-rifle-6", "w_blstrrfl_006", 77, Wield::Rifle),
    ("blaster-carbine", "w_blstrcrbn_001", 20, Wield::Rifle),
    ("blaster-carbine-2", "w_blstrcrbn_002", 20, Wield::Rifle),
    ("blaster-carbine-3", "w_blstrcrbn_003", 20, Wield::Rifle),
    ("blaster-carbine-4", "w_blstrcrbn_004", 20, Wield::Rifle),
    ("blaster-carbine-5", "w_blstrcrbn_005", 20, Wield::Rifle),
    ("repeating-blaster", "w_rptnblstr_001", 23, Wield::Rifle),
    ("repeating-blaster-2", "w_rptnblstr_002", 23, Wield::Rifle),
    ("repeating-blaster-3", "w_rptnblstr_003", 23, Wield::Rifle),
    (
        "heavy-repeating-blaster",
        "w_hvrptbltr_001",
        24,
        Wield::Rifle,
    ),
    ("disruptor-rifle", "w_dsrptrfl_001", 21, Wield::Rifle),
    ("ion-rifle", "w_ionrfl_001", 18, Wield::Rifle),
    ("ion-rifle-2", "w_ionrfl_002", 18, Wield::Rifle),
    ("sonic-rifle", "w_sonicrfl_001", 22, Wield::Rifle),
    ("bowcaster", "w_bowcstr_001", 19, Wield::Rifle),
    ("blaster-pistol", "w_blstrpstl_001", 12, Wield::Pistol),
    ("heavy-blaster", "w_hvyblstr_001", 13, Wield::Pistol),
    ("hold-out-blaster", "w_hldoblst_001", 14, Wield::Pistol),
    ("ion-blaster", "w_ionblstr_001", 15, Wield::Pistol),
    ("disruptor-pistol", "w_dsrptpstl_001", 16, Wield::Pistol),
    ("sonic-pistol", "w_sonicpstl_001", 17, Wield::Pistol),
    (
        "pair-of-blaster-pistols",
        "w_blstrpstl_001",
        12,
        Wield::Pair,
    ),
];

/// The bodies measured: a name, the K1 body model and its head model.
/// Carth's body, as the other posed checks use, and a player woman's.
const BODIES: [(&str, &str, &str); 2] = [
    ("carth", "p_carthbb", "p_carthh"),
    ("woman", "pfbal", "pfha01"),
];

/// How far (degrees) a raised gun's barrel may point off its target.
const BARREL_OFF_MOST: f32 = 0.1;
/// The least distance (metres) between any gun of `GUNS` and the head, all
/// through a shot. The yellow blaster carbine's scope (`w_blstrcrbn_003`)
/// and the bowcaster come within 1.05 cm of Carth's face at the peak of a
/// shot, and the heavy repeating blaster within 0.96 cm.
const HEAD_CLEAR_EACH: f32 = 0.009;
/// The furthest (metres) the support forearm of a gun held at the shoulder may
/// go into the chest during a shot. The trigger forearm lies against the chest,
/// because its elbow points down, so it has the limit of the blaster rifle
/// (`TRIGGER_FOREARM_CLEAR`). It goes in farthest with the disruptor rifle:
/// 4.9 cm on Carth's body and 2.9 cm on a woman's.
const FOREARM_INTO_CHEST_MOST: f32 = 0.015;
/// The least and the most (metres) the right eye may stand above the line
/// of the barrel of a gun held at the shoulder. The eye stands 9.7 cm above
/// the blaster rifle's barrel on Carth, and 15.8 cm above the heavy
/// repeating blaster's on a woman. A blaster carbine seated at the bottom
/// of its grip was held so high that the eye stood 8.4 cm under its barrel.
const EYE_ABOVE_BARREL: std::ops::RangeInclusive<f32> = 0.03..=0.17;

/// One gun raised on one body, aimed level and fired once.
struct Measured {
    /// How far (metres) the head stands from the gun before the shot, and
    /// the least during it.
    head: (f32, f32),
    /// Where the middle of the stock's rear end stands from the gun-side
    /// shoulder joint before the shot (metres): ahead along the aim, up, and
    /// to the right. Only for a gun held at the shoulder.
    stock: Option<[f32; 3]>,
    /// How far (metres) ahead of the gun-side shoulder joint the gun's grip
    /// (the right hand's weapon node) stands along the aim.
    grip_ahead: f32,
    /// The most (metres) the support palm stands from its grip during the
    /// shot. Only for a gun held in both hands.
    support: Option<f32>,
    /// The least (metres) each forearm, right then left, stands outside the
    /// chest during the shot.
    forearms: [f32; 2],
    /// The angle (degrees) between the barrel and the line from the muzzle
    /// to the target, before the shot.
    barrel_off_deg: f32,
    /// How far (metres) the right eye stands above the line of the barrel
    /// through the muzzle, before the shot.
    eye_above_barrel: f32,
    /// How far (degrees) the right wrist is bent from its rest, the right
    /// elbow's inner angle (degrees), and how far (degrees) the right upper
    /// arm stands below level (under 0 when the elbow is above the
    /// shoulder), before the shot.
    wrist_deg: f32,
    elbow_deg: f32,
    elbow_below_deg: f32,
    /// How far (metres) behind the grip the gun's rear end stands, and how
    /// far ahead of it the muzzle stands, along the barrel.
    behind_grip: f32,
    ahead_of_grip: f32,
}

/// `wield`'s gun, a `blaster`, raised on the scene's body, aimed level and
/// fired once.
fn measure(scene: &Scene, wield: Wield, blaster: Blaster) -> Result<Measured, String> {
    let node = |name: &str| scene.node(name);
    let (gun, shoulder, elbow, hand) = (
        node("rhand")?,
        node("rbicep_g")?,
        node("rforearm_g")?,
        node("rhand_g")?,
    );
    let shape = scene.shape(wield);
    let pose = scene.ja_pose(wield, true)?;
    let shooter = Shooter::new(scene, (wield, blaster), &pose)?;
    let (target, forward, right) = (shooter.targets[0], shooter.forward, shooter.right);
    let firing = shooter.firing(Some(0.0), 1.0);
    let (moments, ..) = fired(scene, (wield, blaster, 1.0), &pose)?;
    let before = &moments[0].1;
    let head_at = |globals: &[(Vec3, Quat)], back: f32| {
        let posed = welded_head(scene, wield, globals, (target, back))?;
        head_points(scene, &posed)
    };
    let (head, eye) = head_at(before, 0.0)?;
    let head_before = gap(scene, before, &head)?;
    let mut head_least = f32::INFINITY;
    for (now, globals) in moments.iter().step_by(CLEAR_EVERY) {
        let back = push(&firing, 0, *now).back_m;
        head_least = head_least.min(gap(scene, globals, &head_at(globals, back)?.0)?);
    }
    let (at, turn) = before[gun];
    let along = |point: &Vec3| point.dot(shape.barrel);
    let rearmost = (scene.rifle_points.iter().map(along)).fold(f32::INFINITY, f32::min);
    let stock = (wield == Wield::Rifle).then(|| {
        let off = at + turn * shape.butt - before[shoulder].0;
        [off.dot(forward), off.z, off.dot(right)]
    });
    let grip_ahead = (at - before[shoulder].0).dot(forward);
    let support = (wield == Wield::Rifle).then(|| {
        let grip = shape.foregrip(RIFLE_SUPPORT);
        (moments.iter())
            .map(|(_, globals)| palm(scene, globals, grip))
            .collect::<Result<Vec<f32>, String>>()
            .map(|gaps| gaps.into_iter().fold(0.0, f32::max))
    });
    let support = support.transpose()?;
    let torso = [
        node("torso_g")?,
        node("torsoupr_g")?,
        node("rcollar_g")?,
        node("lcollar_g")?,
    ];
    let mut forearms = [f32::INFINITY; 2];
    for (_, globals) in moments.iter().step_by(CLEAR_EVERY) {
        for (least, name) in forearms.iter_mut().zip(["rforearm_g", "lforearm_g"]) {
            let clear = limb_clearance(scene, globals, (&[node(name)?], &torso), 0.0);
            *least = least.min(clear);
        }
    }
    let muzzle = at + turn * shape.muzzle;
    let barrel = (turn * shape.barrel).normalize_or_zero();
    let barrel_off_deg = barrel.angle_between(target - muzzle).to_degrees();
    let eye_above_barrel = (eye - muzzle - barrel * (eye - muzzle).dot(barrel)).z;
    let rest = &scene.skin.rest;
    let bend = |globals: &[(Vec3, Quat)]| globals[elbow].1.inverse() * globals[hand].1;
    let wrist_deg = bend(before).angle_between(bend(rest)).to_degrees();
    let (s, e, w) = (before[shoulder].0, before[elbow].0, before[hand].0);
    let elbow_deg = (s - e).angle_between(w - e).to_degrees();
    let elbow_below_deg = ((s - e).z / s.distance(e))
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees();
    Ok(Measured {
        head: (head_before, head_least),
        stock,
        grip_ahead,
        support,
        forearms,
        barrel_off_deg,
        eye_above_barrel,
        wrist_deg,
        elbow_deg,
        elbow_below_deg,
        behind_grip: -rearmost,
        ahead_of_grip: shape.muzzle.dot(shape.barrel),
    })
}

/// How far (metres) the support hand's palm (`aim_pose::support_palm`)
/// stands from `grip` (the gun's space) on the body posed as `globals`.
fn palm(scene: &Scene, globals: &[(Vec3, Quat)], grip: Vec3) -> Result<f32, String> {
    let fingers = |end: char| -> Result<Vec3, String> {
        let mut sum = Vec3::ZERO;
        for finger in ['a', 'b', 'c', 'd'] {
            sum += globals[scene.node(&format!("l{finger}fngr{end}_g"))?].0;
        }
        Ok(sum / 4.0)
    };
    let wrist = globals[scene.node("lhand_g")?].0;
    let palm = crate::aim_pose::support_palm(wrist, fingers('b')?, fingers('t')?);
    let (at, turn) = globals[scene.node("rhand")?];
    Ok(palm.distance(at + turn * grip))
}

/// Every gun of `GUNS` raised on the body `body` of `BODIES`, aimed level
/// and fired once. Checked: the gun stays at least `HEAD_CLEAR_EACH` from
/// the head, and a gun at the shoulder points within `BARREL_OFF_MOST` of
/// its target, with its stock's rear end in front of the shoulder joint,
/// the support forearm at most `FOREARM_INTO_CHEST_MOST` into the chest and
/// the trigger forearm at least `TRIGGER_FOREARM_CLEAR` outside it, the
/// trigger elbow no higher than the shoulder, and the right eye above the
/// barrel's line by an amount within `EYE_ABOVE_BARREL`. The support palm
/// and the wrist are measured, not checked: a woman's shorter arm does not
/// reach the far grip of the longest guns. A pistol's barrel is measured
/// before the game turns it back onto its target (`cast::reaim`), so it is
/// not checked here.
fn each_gun(scene: &mut Scene, body: (&str, &str, &str)) -> Result<String, String> {
    let discovery = crate::discover();
    let (name, model, head) = body;
    scene.rebody(&discovery, (model, head))?;
    let (mut seen, mut failed) = (Vec::new(), false);
    for (gun, model, row, wield) in GUNS {
        let Some(sim::combat::Delivery::Blaster(blaster)) =
            sim::combat::Delivery::of_base_item(row)
        else {
            return Err(format!("{gun}: baseitems.2da row {row} is no blaster"));
        };
        if scene.regun(&discovery, (model, wield)).is_err() {
            seen.push(format!("{gun} ({model}): the install has no such model"));
            continue;
        }
        let m = measure(scene, wield, blaster)?;
        let (before, least) = m.head;
        let [right, left] = m.forearms;
        let shouldered = m.stock.is_some();
        failed |= least < HEAD_CLEAR_EACH
            || (shouldered && m.barrel_off_deg > BARREL_OFF_MOST)
            || m.stock.is_some_and(|[ahead, ..]| ahead <= 0.0)
            || (shouldered && (right < TRIGGER_FOREARM_CLEAR || left < -FOREARM_INTO_CHEST_MOST))
            || (shouldered && m.elbow_below_deg < 0.0)
            || (shouldered && !EYE_ABOVE_BARREL.contains(&m.eye_above_barrel));
        let stock = m.stock.map_or(String::new(), |[ahead, up, aside]| {
            format!(
                ", the stock's rear end {ahead:.4} m ahead of the shoulder joint, {up:.4} m above it and {aside:.4} m to its right"
            )
        });
        let support = m.support.map_or(String::new(), |gap| {
            format!(", the support palm at most {gap:.4} m from its grip")
        });
        seen.push(format!(
            "{gun} ({model}) on {name}: the head {before:.4} m from the gun before the shot and at least {least:.4} m during it{stock}, the grip {:.4} m ahead of the shoulder joint{support}, the right forearm {right:.4} m and the left {left:.4} m outside the chest, the barrel {:.3} degrees off its target, the right eye {:.4} m above the barrel's line, the right wrist bent {:.1} degrees, the right elbow at {:.1} degrees and the right upper arm {:.1} degrees below level; the gun ends {:.4} m behind its grip and its muzzle stands {:.4} m ahead of it",
            m.grip_ahead,
            m.barrel_off_deg,
            m.eye_above_barrel,
            m.wrist_deg,
            m.elbow_deg,
            m.elbow_below_deg,
            m.behind_grip,
            m.ahead_of_grip,
        ));
    }
    check(!failed, seen.join("; "))
}

/// One gun held in both hands, carried at the low ready on a body seen from
/// outside (`fp_hands::Outside::poses`).
struct Carried {
    /// The least (metres) the trigger arm's upper arm and its forearm stand
    /// outside the body's torso, under 0 when they are inside it. The upper
    /// arm counts from `UPPER_ARM_FROM` below the shoulder joint, since the
    /// shoulder's own skin joins the chest.
    upper: f32,
    fore: f32,
    /// The same for the support arm.
    support: [f32; 2],
    /// Where the trigger elbow and the trigger wrist stand from the
    /// shoulder joint (metres): ahead, out to the right, and up.
    elbow: [f32; 3],
    wrist: [f32; 3],
    /// How far (degrees) the trigger arm's upper arm stands from hanging
    /// straight down.
    from_hanging: f32,
    /// How far (metres) the support palm stands from the gun's underside
    /// where it holds the gun, and how far (metres) back along the barrel
    /// from its usual place that is (`asset_ja::rig::carried_support`).
    palm: f32,
    slid: f32,
}

/// How far (metres) below the shoulder joint the upper arm's skin starts to
/// count against the torso (`Carried::upper`).
const UPPER_ARM_FROM: f32 = 0.12;
/// The furthest (metres) the trigger forearm of a gun carried at the low
/// ready may go into the torso. A forearm that hangs beside the body touches
/// the body's side, and the skin of the two overlaps there. Every gun
/// measures 5.0 cm at most on Carth's body (the ion rifle), and every forearm
/// stands outside a player woman's body.
const CARRIED_FOREARM_INTO_BODY_MOST: f32 = 0.05;
/// The furthest (metres) the support palm of a gun carried at the low
/// ready may stand from the gun's underside. It stands 0.4 to 1.5 cm from
/// it on Carth's body and 0.1 to 2.5 cm on a player woman's. With the gun
/// kept in its place and the hand at its usual place, the ion rifle's palm
/// stood 13.2 cm from the gun on Carth's body and 16.5 cm on the woman's.
const CARRIED_PALM_MOST: f32 = 0.05;

/// The body `globals` poses, as triangles in the KOTOR model's space, and
/// the gun's muzzle, seat and grip, written to `name` in the folder that
/// the environment variable `KJK_CARRY_DUMP` names. A picture can be drawn
/// from the file. Nothing is written with the variable unset.
fn dump(scene: &Scene, globals: &[(Vec3, Quat)], shape: &GunShape, name: &str) {
    let Ok(folder) = std::env::var("KJK_CARRY_DUMP") else {
        return;
    };
    let Ok(weapon) = scene.node("rhand") else {
        return;
    };
    let _ = std::fs::create_dir_all(&folder);
    let posed = scene.skin.posed(globals);
    let mut text = String::new();
    for corners in &scene.skin.triangles {
        for &corner in corners {
            let p = posed[corner].0;
            text.push_str(&format!("{:.4} {:.4} {:.4} ", p.x, p.y, p.z));
        }
        text.push('\n');
    }
    let (at, turn) = globals[weapon];
    for point in [shape.muzzle, shape.seat, Vec3::ZERO] {
        let p = at + turn * point;
        text.push_str(&format!("gun {:.4} {:.4} {:.4}\n", p.x, p.y, p.z));
    }
    let _ = std::fs::write(format!("{folder}/{name}.txt"), text);
}

/// `wield`'s gun, a `blaster`, carried at the low ready on the scene's body.
fn carried(scene: &Scene, wield: Wield, blaster: Blaster, name: &str) -> Result<Carried, String> {
    let node = |name: &str| scene.node(name);
    let shape = scene.shape(wield);
    let pose = scene.ja_pose(wield, false)?;
    let mut shooter = Shooter::new(scene, (wield, blaster), &pose)?;
    let hold = if blaster == Blaster::Repeater {
        crate::fp_hands::Hold::Heavy
    } else {
        crate::fp_hands::Hold::Rifle
    };
    let length = (shape.muzzle - shape.seat).dot(shape.barrel).max(0.2);
    let (muzzle, aim) = crate::fp_hands::carried_outside(
        crate::fp_hands::Outside::of(hold, (false, false), 0.0, true)
            .poses()
            .relaxed,
        (length, 1.0),
        0.0,
    );
    // The game's space looks along +X with +Y to its left. A KOTOR body
    // looks along +Y with +X to its right.
    let to_model = |v: Vec3| Vec3::new(-v.y, v.x, v.z);
    shooter.ease = Some(asset_ja::rig::Ease {
        hold: to_model(muzzle),
        target: to_model(aim),
        share: 1.0,
        kicks: false,
    });
    let firing = shooter.firing(None, 0.0);
    let globals = shooter.at(&pose, &firing, (0.0, false));
    let torso = [
        node("torso_g")?,
        node("torsoupr_g")?,
        node("rcollar_g")?,
        node("lcollar_g")?,
    ];
    let clear = |limb: &str, beyond: f32| -> Result<f32, String> {
        Ok(limb_clearance(
            scene,
            &globals,
            (&[node(limb)?], &torso),
            beyond,
        ))
    };
    let (shoulder, elbow, wrist) = (
        globals[node("rbicep_g")?].0,
        globals[node("rforearm_g")?].0,
        globals[node("rhand_g")?].0,
    );
    let from = |point: Vec3| {
        let off = point - shoulder;
        [off.dot(shooter.forward), off.dot(shooter.right), off.z]
    };
    let from_hanging = (elbow - shoulder).angle_between(Vec3::NEG_Z).to_degrees();
    dump(scene, &globals, shape, &format!("{name}-carried"));
    // The support palm against the gun's underside: the nearest place to it
    // on the line back along the barrel from where the hand usually holds
    // the gun.
    let usual = shape.foregrip(RIFLE_SUPPORT);
    let (mut palm_gap, mut slid) = (f32::INFINITY, 0.0);
    for step in 0..=60 {
        let back = step as f32 * 0.005;
        if usual.dot(shape.barrel) - back < 0.0 {
            break;
        }
        let gap = palm(scene, &globals, usual - shape.barrel * back)?;
        if gap < palm_gap {
            (palm_gap, slid) = (gap, back);
        }
    }
    Ok(Carried {
        upper: clear("rbicep_g", UPPER_ARM_FROM)?,
        fore: clear("rforearm_g", 0.0)?,
        support: [
            clear("lbicep_g", UPPER_ARM_FROM)?,
            clear("lforearm_g", 0.0)?,
        ],
        elbow: from(elbow),
        wrist: from(wrist),
        from_hanging,
        palm: palm_gap,
        slid,
    })
}

/// Every gun of `GUNS` that is held in both hands, carried at the low ready
/// on the body `body` of `BODIES`, as a body seen from outside carries it.
/// A model that the install does not have is left out.
///
/// Checked: the trigger forearm goes no further than
/// `CARRIED_FOREARM_INTO_BODY_MOST` into the torso, and the support palm
/// stands within `CARRIED_PALM_MOST` of the gun's underside. Measured, not
/// checked: the trigger arm's upper arm and the support arm against the
/// torso, where the trigger elbow and wrist stand from the shoulder joint,
/// how far the upper arm stands from hanging straight down, and how far
/// back along the gun the support hand holds it.
///
/// The same guns raised and aimed level are measured as well, not checked:
/// how far the trigger arm's upper arm stands below level, the elbow's
/// inner angle, each forearm against the chest, and how far the trigger
/// wrist is bent from its rest.
///
/// With the environment variable `KJK_CARRY_DUMP` naming a folder, each
/// gun's carried body and raised body are written there (`dump`).
fn each_gun_carried(scene: &mut Scene, body: (&str, &str, &str)) -> Result<String, String> {
    let discovery = crate::discover();
    let (name, model, head) = body;
    scene.rebody(&discovery, (model, head))?;
    let (mut seen, mut failed) = (Vec::new(), false);
    for (gun, model, row, wield) in GUNS {
        if wield != Wield::Rifle {
            continue;
        }
        let Some(sim::combat::Delivery::Blaster(blaster)) =
            sim::combat::Delivery::of_base_item(row)
        else {
            return Err(format!("{gun}: baseitems.2da row {row} is no blaster"));
        };
        if scene.regun(&discovery, (model, wield)).is_err() {
            seen.push(format!("{gun} ({model}): the install has no such model"));
            continue;
        }
        let m = carried(scene, wield, blaster, &format!("{gun}-{name}"))?;
        failed |= m.fore < -CARRIED_FOREARM_INTO_BODY_MOST || m.palm > CARRIED_PALM_MOST;
        let up = measure(scene, wield, blaster)?;
        if std::env::var("KJK_CARRY_DUMP").is_ok() {
            let pose = scene.ja_pose(wield, true)?;
            let mut shooter = Shooter::new(scene, (wield, blaster), &pose)?;
            let firing = shooter.firing(None, 1.0);
            let globals = shooter.at(&pose, &firing, (0.0, false));
            dump(
                scene,
                &globals,
                scene.shape(wield),
                &format!("{gun}-{name}-raised"),
            );
        }
        seen.push(format!(
            "{gun} on {name}, carried: the trigger forearm {:.4} m and the upper arm {:.4} m outside the torso, the support forearm {:.4} m and upper arm {:.4} m, the trigger elbow {:.3?} and wrist {:.3?} from the shoulder joint (ahead, right, up), the upper arm {:.1}° from hanging straight down, the support palm {:.4} m from the gun, {:.3} m back along it; raised: the upper arm {:.1}° below level, the elbow's inner angle {:.1}°, the forearms {:.4} m and {:.4} m outside the chest, the wrist bent {:.1}°",
            m.fore,
            m.upper,
            m.support[1],
            m.support[0],
            m.elbow,
            m.wrist,
            m.from_hanging,
            m.palm,
            m.slid,
            up.elbow_below_deg,
            up.elbow_deg,
            up.forearms[0],
            up.forearms[1],
            up.wrist_deg,
        ));
    }
    check(!failed, seen.join("; "))
}

/// How far (metres) the middle of the blaster rifle's barrel tip stands to
/// the left of its muzzle hook, at the least and at the most
/// (`GunShape::tip_across`). K1's own model measures 2.4 mm.
const RIFLE_TIP_LEFT: (f32, f32) = (0.0015, 0.0035);

/// The middle of each gun's barrel tip, across from its muzzle hook
/// (`GunShape::tip_across`). A gun aimed in first person is held with that
/// middle in the middle of the view (`cast::sights_held`). A model that the
/// install does not have is left out.
///
/// Checked: the blaster rifle's tip stands to the left of its hook by a
/// distance inside `RIFLE_TIP_LEFT`, and no gun's tip stands further than
/// 5 mm from its hook.
fn barrel_tips(scene: &mut Scene) -> Result<String, String> {
    let discovery = crate::discover();
    let (mut seen, mut failed) = (Vec::new(), false);
    for (gun, model, _, wield) in GUNS {
        if wield == Wield::Pair || scene.regun(&discovery, (model, wield)).is_err() {
            continue;
        }
        let tip = scene.shape(wield).tip_across;
        failed |= tip.abs() > 0.005;
        if model == "w_blstrrfl_001" {
            failed |= !(RIFLE_TIP_LEFT.0..=RIFLE_TIP_LEFT.1).contains(&-tip);
        }
        seen.push(format!("{gun} ({model}) {:.1} mm", tip * 1000.0));
    }
    check(
        !failed,
        format!(
            "the middle of the barrel's tip, to the right of the muzzle hook: {}",
            seen.join(", ")
        ),
    )
}

/// The checks of `each_gun` and `each_gun_carried`, one of each for each
/// body, and `barrel_tips`, named `NAMES`.
pub(super) const NAMES: [&str; 5] = [
    "each_gun_raised_on_carth",
    "each_gun_raised_on_a_woman",
    "each_gun_carried_on_carth",
    "each_gun_carried_on_a_woman",
    "barrel_tips_measured",
];

pub(super) fn checks(scene: &mut Scene) -> Vec<(&'static str, Result<String, String>)> {
    let mut checks: Vec<_> = (NAMES.into_iter().zip(BODIES))
        .map(|(name, body)| (name, each_gun(scene, body)))
        .collect();
    for (name, body) in NAMES[2..].iter().zip(BODIES) {
        checks.push((name, each_gun_carried(scene, body)));
    }
    checks.push((NAMES[4], barrel_tips(scene)));
    checks
}
