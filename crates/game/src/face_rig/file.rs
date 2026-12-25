//! Reads a head's face file (`models/<head>.kjkface`, docs/FACE.md).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use asset_odyssey::face::{FaceFile, LIP_SHAPES, Meet, Opens, PARTS, Tuck};
use bevy::log::warn;
use vfs::resolver::Resolver;

/// The version of the format that this engine reads.
const VERSION: u32 = 1;

/// The names of the OpenXR face controls. A name that ends in `_l` or `_r`
/// is the left or the right side of the character's own face.
pub const CONTROLS: [&str; 68] = [
    "brow_lowerer_l",
    "brow_lowerer_r",
    "cheek_puff_l",
    "cheek_puff_r",
    "cheek_raiser_l",
    "cheek_raiser_r",
    "cheek_suck_l",
    "cheek_suck_r",
    "chin_raiser_b",
    "chin_raiser_t",
    "dimpler_l",
    "dimpler_r",
    "eyes_closed_l",
    "eyes_closed_r",
    "eyes_look_down_l",
    "eyes_look_down_r",
    "eyes_look_left_l",
    "eyes_look_left_r",
    "eyes_look_right_l",
    "eyes_look_right_r",
    "eyes_look_up_l",
    "eyes_look_up_r",
    "inner_brow_raiser_l",
    "inner_brow_raiser_r",
    "jaw_drop",
    "jaw_sideways_left",
    "jaw_sideways_right",
    "jaw_thrust",
    "lid_tightener_l",
    "lid_tightener_r",
    "lip_corner_depressor_l",
    "lip_corner_depressor_r",
    "lip_corner_puller_l",
    "lip_corner_puller_r",
    "lip_funneler_lb",
    "lip_funneler_lt",
    "lip_funneler_rb",
    "lip_funneler_rt",
    "lip_pressor_l",
    "lip_pressor_r",
    "lip_pucker_l",
    "lip_pucker_r",
    "lip_stretcher_l",
    "lip_stretcher_r",
    "lip_suck_lb",
    "lip_suck_lt",
    "lip_suck_rb",
    "lip_suck_rt",
    "lip_tightener_l",
    "lip_tightener_r",
    "lips_toward",
    "lower_lip_depressor_l",
    "lower_lip_depressor_r",
    "mouth_left",
    "mouth_right",
    "nose_wrinkler_l",
    "nose_wrinkler_r",
    "outer_brow_raiser_l",
    "outer_brow_raiser_r",
    "upper_lid_raiser_l",
    "upper_lid_raiser_r",
    "upper_lip_raiser_l",
    "upper_lip_raiser_r",
    "tongue_out",
    "tongue_left",
    "tongue_right",
    "tongue_up",
    "tongue_down",
];

/// The controls that turn the eyeballs. The engine turns them itself, so
/// every head has these controls, also when its file does not name them.
pub const LOOKS: [&str; 8] = [
    "eyes_look_down_l",
    "eyes_look_down_r",
    "eyes_look_left_l",
    "eyes_look_left_r",
    "eyes_look_right_l",
    "eyes_look_right_r",
    "eyes_look_up_l",
    "eyes_look_up_r",
];

/// A control's name as the engine keeps it: lowercase, and `jaw_drop` for
/// `jaw_open`, which some tools write.
pub fn control_name(name: &str) -> String {
    let name = name.trim().to_ascii_lowercase();
    if name == "jaw_open" {
        return "jaw_drop".to_string();
    }
    name
}

#[derive(serde::Deserialize)]
struct Raw {
    version: u32,
    drivers: Vec<String>,
    #[serde(default)]
    limits: Option<Vec<[[f32; PARTS]; 2]>>,
    bones: Vec<String>,
    follow: Vec<Vec<f32>>,
    #[serde(default)]
    controls: Vec<String>,
    #[serde(default)]
    control: Vec<Vec<f32>>,
    #[serde(default)]
    visemes: Option<Vec<Vec<f32>>>,
    #[serde(default)]
    blink: Option<RawBlink>,
    #[serde(default)]
    larger: f32,
    #[serde(default)]
    meet: BTreeMap<String, String>,
    #[serde(default)]
    tuck: Option<RawTuck>,
    #[serde(default)]
    opens: Option<RawOpens>,
}

#[derive(serde::Deserialize)]
struct RawOpens {
    control: Vec<f32>,
    follow: Vec<f32>,
}

#[derive(serde::Deserialize)]
struct RawTuck {
    toward: (f32, f32),
    jaw: f32,
    suck: f32,
    lift: Option<(f32, f32)>,
}

#[derive(serde::Deserialize)]
struct RawBlink {
    left: Option<String>,
    right: Option<String>,
}

/// The numbers of `rows` column after column, `rows` having to be `height`
/// rows of `width` finite numbers.
fn columns(
    name: &str,
    rows: &[Vec<f32>],
    (height, width): (usize, usize),
) -> Result<Vec<f32>, String> {
    if rows.len() != height {
        return Err(format!(
            "`{name}` has {} rows and needs {height}",
            rows.len()
        ));
    }
    if let Some((at, row)) = (rows.iter().enumerate()).find(|(_, row)| row.len() != width) {
        return Err(format!(
            "row {at} of `{name}` has {} numbers and needs {width}",
            row.len()
        ));
    }
    if rows.iter().flatten().any(|number| !number.is_finite()) {
        return Err(format!("`{name}` has a number that is not finite"));
    }
    Ok((0..width)
        .flat_map(|column| rows.iter().map(move |row| row[column]))
        .collect())
}

/// The lowest and the highest value of every number of `drivers`.
fn limits(raw: &[[[f32; PARTS]; 2]], drivers: &[String]) -> Result<Vec<(f32, f32)>, String> {
    if raw.len() != drivers.len() {
        return Err(format!(
            "`limits` has {} entries and needs {}, one for each driver",
            raw.len(),
            drivers.len()
        ));
    }
    for ([low, high], driver) in raw.iter().zip(drivers) {
        let holds_rest = |(low, high): (&f32, &f32)| {
            low.is_finite() && high.is_finite() && *low <= 0.0 && *high >= 0.0
        };
        if !low.iter().zip(high).all(holds_rest) {
            return Err(format!(
                "`limits` of {driver}: the lowest values must be 0 or less and the highest 0 or more"
            ));
        }
    }
    Ok(raw
        .iter()
        .flat_map(|[low, high]| low.iter().copied().zip(high.iter().copied()))
        .collect())
}

/// Reads the bytes of a face file.
pub fn parse(bytes: &[u8]) -> Result<FaceFile, String> {
    let raw: Raw = serde_json::from_slice(bytes).map_err(|why| why.to_string())?;
    if raw.version != VERSION {
        return Err(format!(
            "version {} is not known, this engine reads version {VERSION}",
            raw.version
        ));
    }
    if !(-0.5..=0.5).contains(&raw.larger) {
        return Err(format!("`larger` is {}, not -0.5 to 0.5", raw.larger));
    }
    let lower = |names: Vec<String>| -> Vec<String> {
        (names.iter())
            .map(|name| name.trim().to_ascii_lowercase())
            .collect()
    };
    let (drivers, bones) = (lower(raw.drivers), lower(raw.bones));
    let mut controls: Vec<String> = raw.controls.iter().map(|name| control_name(name)).collect();
    for (what, names) in [
        ("drivers", &drivers),
        ("bones", &bones),
        ("controls", &controls),
    ] {
        if let Some((at, name)) =
            (names.iter().enumerate()).find(|(at, name)| names[..*at].contains(name))
        {
            return Err(format!("`{what}` names {name} twice, again at {at}"));
        }
    }
    let limits = match raw.limits {
        Some(raw) => limits(&raw, &drivers)?,
        None => Vec::new(),
    };
    let rows = bones.len() * PARTS;
    let follow = columns("follow", &raw.follow, (rows, drivers.len() * PARTS))?;
    let mut control = if controls.is_empty() {
        Vec::new()
    } else {
        columns("control", &raw.control, (rows, controls.len()))?
    };
    let mut visemes = raw.visemes.unwrap_or(Vec::new());
    if !visemes.is_empty() {
        columns("visemes", &visemes, (LIP_SHAPES, controls.len()))?;
    }
    let mut blink = [None, None];
    if let Some(sides) = raw.blink {
        for (place, name) in blink.iter_mut().zip([sides.left, sides.right]) {
            let Some(name) = name.map(|name| control_name(&name)) else {
                continue;
            };
            let at = controls.iter().position(|control| *control == name);
            *place = Some(at.ok_or(format!("`blink` names {name}, which is not in `controls`"))?);
        }
    }
    let mut meet = [Vec::new(), Vec::new()];
    for (control, muscle) in &raw.meet {
        let find = |name: &str| {
            let name = control_name(name);
            let at = controls.iter().position(|control| *control == name);
            at.ok_or(format!("`meet` names {name}, which is not in `controls`"))
        };
        let side = match muscle {
            name if name.ends_with("_l") => 0,
            name if name.ends_with("_r") => 1,
            name => return Err(format!("`meet` needs the control of one side, not {name}")),
        };
        meet[side].push(Meet {
            control: find(control)?,
            muscle: find(muscle)?,
        });
    }
    let mut opens = raw.opens.map(|raw| Opens {
        control: raw.control,
        follow: raw.follow,
    });
    if let Some(opens) = &opens {
        for (what, numbers, needs) in [
            ("control", &opens.control, controls.len()),
            ("follow", &opens.follow, drivers.len() * PARTS),
        ] {
            if numbers.len() != needs || !numbers.iter().all(|number| number.is_finite()) {
                return Err(format!("`{what}` of `opens` needs {needs} finite numbers"));
            }
        }
    }
    // A look control that the file leaves out moves the eyeball alone.
    for look in LOOKS {
        if !controls.iter().any(|name| name == look) {
            controls.push(look.to_string());
            control.resize(control.len() + rows, 0.0);
            if let Some(opens) = &mut opens {
                opens.control.push(0.0);
            }
            for shape in &mut visemes {
                shape.push(0.0);
            }
        }
    }
    let tuck = raw.tuck.map_or(Tuck::default(), |tuck| Tuck {
        toward: tuck.toward,
        jaw: tuck.jaw,
        suck: tuck.suck,
        lift: tuck.lift.unwrap_or(Tuck::default().lift),
    });
    let numbers = [
        tuck.toward.0,
        tuck.toward.1,
        tuck.jaw,
        tuck.suck,
        tuck.lift.0,
        tuck.lift.1,
    ];
    if !numbers.iter().all(|number| number.is_finite()) || !(0.0..=1.0).contains(&tuck.jaw) {
        return Err("`tuck` needs finite numbers and a `jaw` between 0 and 1".into());
    }
    Ok(FaceFile {
        drivers,
        limits,
        bones,
        controls,
        follow,
        control,
        visemes: visemes.into_iter().flatten().collect(),
        blink,
        larger: raw.larger,
        meet,
        tuck,
        opens,
    })
}

/// The face files read so far, by the hash of their bytes, so a head that
/// many characters wear is read once. A file that does not read is kept too,
/// so its warning is given once.
static READ: Mutex<Option<HashMap<blake3::Hash, Option<Arc<FaceFile>>>>> = Mutex::new(None);

/// The most face files kept. Studio reads a new one at every change on disk.
const KEPT: usize = 64;

/// The face file of head `model`, from the mod that supplied the model. A
/// model for a distance (`<head>_lod1`) uses the file of its head.
pub fn load(resolver: &Resolver, model: &str) -> Option<Arc<FaceFile>> {
    let bytes = crate::model_file::beside(resolver, model, "kjkface")?;
    let key = blake3::hash(&bytes);
    let mut read = READ.lock().ok()?;
    let read = read.get_or_insert_with(HashMap::new);
    if let Some(file) = read.get(&key) {
        return file.clone();
    }
    let file = match parse(&bytes) {
        Ok(file) => {
            for (at, name) in file.controls.iter().enumerate() {
                let own = (file.meet.iter().flatten()).any(|meet| meet.control == at);
                if !own && !CONTROLS.contains(&name.as_str()) {
                    warn!("{model}.kjkface: control {name} is not one of the OpenXR names");
                }
            }
            Some(Arc::new(file))
        }
        Err(why) => {
            warn!("{model}.kjkface is not used: {why}");
            None
        }
    };
    if read.len() >= KEPT {
        read.clear();
    }
    read.insert(key, file.clone());
    file
}
