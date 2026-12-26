//! Which group a clip belongs to, and what its hands hold.

use serde::{Deserialize, Serialize};

use crate::weapon::Held;

/// What kind of motion a clip is. The report has one row for each group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Walk,
    Run,
    Turn,
    Crouch,
    Jump,
    Flip,
    Roll,
    Fall,
    Climb,
    Ready,
    Draw,
    Saber,
    Melee,
    Fists,
    Kick,
    Blaster,
    Grenade,
    Force,
    Block,
    Dodge,
    Hit,
    Lock,
    Death,
    Lying,
    GetUp,
    Sit,
    Stand,
    Talk,
    Use,
    Ride,
    Swim,
    Cutscene,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Kind {
    pub group: Group,
    pub held: Held,
    /// The character moves over the floor while the clip stays in place.
    pub gait: bool,
    /// The last frame runs on into the first.
    pub looped: bool,
    /// The game plays it in the air, on a wall, on a slope or in a saddle, so
    /// that the clip's own floor says nothing.
    pub air: bool,
    /// The clip of an actor in a staged cutscene. It holds the way of the
    /// actor through the scene, and the floor of the scene is not at the
    /// model's root. The game leaves the feet as the clip has them.
    pub staged: bool,
}

/// Whether the model `source` is an actor of a staged cutscene: its name
/// starts with the name of the area (`m01aa_c01_char01`, `153har_...`).
pub fn staged(source: &str) -> bool {
    let letters = source.as_bytes();
    let digits = |from: usize, to: usize| {
        (letters.get(from..to)).is_some_and(|part| part.iter().all(u8::is_ascii_digit))
    };
    source.starts_with('m') && digits(1, 3) || digits(0, 3)
}

const fn kind(group: Group, held: Held) -> Kind {
    Kind {
        group,
        held,
        gait: false,
        looped: false,
        air: false,
        staged: false,
    }
}

/// KOTOR's name for a clip.
pub fn kotor(name: &str) -> Kind {
    let name = name.to_ascii_lowercase();
    if let Some(found) = combat(&name) {
        return found;
    }
    let suffix = |stem: &str| -> Option<Held> {
        Some(match name.strip_prefix(stem)? {
            "" | "inj" | "back" | "fst" => Held::Nothing,
            "ss" => Held::Single,
            "st" => Held::Staff,
            "ds" => Held::Dual,
            "rf" => Held::Rifle,
            _ => return None,
        })
    };
    for (stem, group) in [("walk", Group::Walk), ("run", Group::Run)] {
        if let Some(held) = suffix(stem) {
            return Kind {
                gait: true,
                looped: true,
                ..kind(group, held)
            };
        }
    }
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    let starts = |words: &[&str]| words.iter().any(|w| name.starts_with(w));
    let mut found = kind(Group::Other, Held::Nothing);
    found.looped = starts(&[
        "pause", "idle", "tlk", "talk", "listen", "dance", "meditate", "sleep",
    ]) || name.ends_with("lp")
        || matches!(
            name.as_str(),
            "dead" | "dead1" | "dead3" | "prone" | "sit" | "kneel" | "choke"
        );
    found.group = if starts(&["cut", "animloop"])
        || name.len() >= 6 && name[..name.len() - 1].starts_with("cut")
    {
        Group::Cutscene
    } else if starts(&["turn"]) {
        Group::Turn
    } else if starts(&[
        "cast",
        "force",
        "fblock",
        "throwsab",
        "catchsab",
        "whirlwind",
        "horror",
        "choke",
    ]) {
        if starts(&["throwsab", "catchsab"]) {
            found.held = Held::Single;
        }
        Group::Force
    } else if starts(&["throwgren"]) {
        Group::Grenade
    } else if starts(&["getup", "standup", "sitstand"]) {
        Group::GetUp
    } else if starts(&["dead", "prone", "sleep", "talkprone"]) {
        Group::Lying
    } else if starts(&["die", "lhandchop"]) {
        Group::Death
    } else if starts(&["diveroll"]) {
        Group::Roll
    } else if starts(&["sit", "kneel", "meditates"]) {
        Group::Sit
    } else if has(&["damage", "spasm", "paralyz", "shake"]) {
        Group::Hit
    } else if starts(&[
        "pause",
        "idle",
        "neutral",
        "standstill",
        "meditate",
        "stealth",
        "deflect",
    ]) {
        Group::Stand
    } else if starts(&[
        "use",
        "unlock",
        "setmine",
        "disable",
        "inject",
        "treat",
        "getfrom",
        "equip",
        "itemequip",
        "activate",
        "scan",
    ]) {
        Group::Use
    } else if starts(&[
        "tlk", "talk", "listen", "taunt", "victory", "salute", "bow", "greet", "dance", "nod",
        "hturn", "point", "shrug", "persuade", "flirt", "evil", "good", "roll", "touch", "up",
        "down", "emotion",
    ]) {
        Group::Talk
    } else {
        Group::Other
    };
    found
}

/// KOTOR's combat clips: a letter for the kind of fight, the number of the
/// weapon, a letter for the action and its number (`c2a1`, `f4d2b`).
fn combat(name: &str) -> Option<Kind> {
    let rest = name.strip_prefix(['b', 'c', 'f', 'g', 'm'])?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let weapon: u8 = rest.get(..digits)?.parse().ok()?;
    let mut rest = rest[digits..].chars();
    let action = rest.next()?;
    if !rest.next()?.is_ascii_digit() {
        return None;
    }
    let held = match weapon {
        1 => Held::Baton,
        2 => Held::Single,
        3 => Held::Staff,
        4 => Held::Dual,
        5 => Held::Pistol,
        6 => Held::Pistols,
        7 => Held::Rifle,
        9 => Held::Heavy,
        // 8 is KOTOR 1's bare hands, 10 KOTOR 2's, and 11 its wrist
        // launcher, which is worn on the arm.
        8 | 10 | 11 => Held::Nothing,
        _ => return None,
    };
    let gun = matches!(weapon, 5 | 6 | 7 | 9 | 11);
    let fists = matches!(weapon, 8 | 10);
    let attack = if gun {
        Group::Blaster
    } else if fists {
        Group::Fists
    } else if weapon == 1 {
        Group::Melee
    } else {
        Group::Saber
    };
    let mut found = kind(
        match action {
            'a' | 'x' | 'y' | 'z' => attack,
            'r' => Group::Ready,
            'w' | 'f' => Group::Draw,
            'p' | 'n' => Group::Block,
            'g' => Group::Dodge,
            'd' => Group::Hit,
            _ => return None,
        },
        held,
    );
    found.looped = action == 'r';
    Some(found)
}

/// Jedi Academy's name for a sequence.
pub fn jedi_academy(name: &str, loops: bool) -> Kind {
    let upper = name.to_ascii_uppercase();
    let body = upper
        .strip_prefix("BOTH_")
        .or_else(|| upper.strip_prefix("TORSO_"))
        .or_else(|| upper.strip_prefix("LEGS_"))
        .unwrap_or(&upper);
    let starts = |words: &[&str]| words.iter().any(|w| body.starts_with(w));
    let has = |words: &[&str]| words.iter().any(|w| body.contains(w));
    let held = if starts(&["VS_", "VT_"]) || upper.starts_with("LEGS_") || starts(&["ROOT"]) {
        Held::Nothing
    } else if has(&["DUAL"])
        || style(body) == Some(6)
        || starts(&["SPINATTACK6", "JUMPATTACK6", "LK_DL"])
    {
        Held::Dual
    } else if has(&["STAFF"])
        || style(body) == Some(7)
        || starts(&[
            "SPINATTACK7",
            "JUMPATTACK7",
            "LK_ST",
            "FLIP_ATTACK7",
            "FLIP_HOLD7",
        ])
    {
        Held::Staff
    } else if style(body).is_some()
        || starts(&[
            "LK_",
            "CWCIRCLE",
            "CCWCIRCLE",
            "BF1",
            "BF2",
            "STAND2",
            "WALK2",
            "WALKBACK2",
            "RUN2",
            "RUNBACK2",
            "SABER",
            "SHOWOFF",
            "VICTORY",
            "LUNGE2",
            "FORCELEAP2",
            "JUMPFLIP",
            "STABDOWN",
            "ROLL_STAB",
            "ALORA",
            "ATTACK_BACK",
            "CROUCHATTACK",
            "BUTTERFLY",
            "FJSS",
            "DEFLECT",
            "PULL_IMPALE",
            "FORCELONGLEAP",
            "HANG_ATTACK",
            "ENGAGE",
            "LOSE_SABER",
            "ATTACK1",
            "TAVION_SWORD",
        ]) && !starts(&["ATTACK10", "ATTACK11"])
    {
        Held::Single
    } else if starts(&["ATTACK2", "WEAPONREADY2", "WEAPONIDLE2", "STAND4TOATTACK2"]) {
        Held::Pistol
    } else if starts(&[
        "ATTACK3",
        "ATTACK4",
        "WEAPONREADY3",
        "WEAPONREADY4",
        "WEAPONIDLE3",
        "WEAPONIDLE4",
        "STAND3",
        "GUARD_IDLE",
        "RUN4",
        "TUSKEN",
    ]) {
        Held::Rifle
    } else {
        Held::Nothing
    };
    let group = if starts(&["VS_", "VT_", "GUNSIT"]) {
        Group::Ride
    } else if starts(&["FACE", "ROOT"]) || upper.starts_with("FACE") {
        Group::Other
    } else if starts(&["A7_KICK"]) {
        Group::Kick
    } else if starts(&[
        "LK_",
        "CWCIRCLE",
        "CCWCIRCLE",
        "BF1",
        "BF2",
        "KYLE_",
        "PLAYER_PA",
        "SABERKILL",
        "GRABBED",
        "HUGG",
        "RELEASED",
        "PULLED",
    ]) {
        Group::Lock
    } else if starts(&["DEATH", "FALLDEATH", "DISMEMBER", "RIGHTHANDCHOPPED"]) {
        Group::Death
    } else if starts(&["DEAD", "FALLDEAD", "SLEEP1"]) {
        Group::Lying
    } else if starts(&["GETUP", "FORCE_GETUP"]) {
        Group::GetUp
    } else if starts(&[
        "PAIN",
        "HIT",
        "BASHED",
        "KNOCKDOWN",
        "CHOKE",
        "SONICPAIN",
        "CHOKING",
        "WIND",
    ]) {
        Group::Hit
    } else if starts(&["DODGE", "BLOCK"]) {
        Group::Dodge
    } else if starts(&["ROLL"]) {
        Group::Roll
    } else if starts(&[
        "FLIP",
        "ARIAL",
        "CARTWHEEL",
        "BUTTERFLY",
        "ALORA_FLIP",
        "BACK_FLIP",
        "WALL_FLIP",
        "WALL_RUN",
        "FORCEWALL",
    ]) {
        Group::Flip
    } else if starts(&[
        "JUMPATTACK",
        "JUMPFLIP",
        "FORCELEAP",
        "FORCELONGLEAP",
        "FJSS",
    ]) {
        Group::Saber
    } else if starts(&["JUMP", "LAND", "FORCEJUMP", "FORCELAND", "HOP"]) {
        Group::Jump
    } else if starts(&["INAIR", "FORCEINAIR"]) {
        Group::Fall
    } else if starts(&["CEILING", "HANG"]) {
        Group::Climb
    } else if starts(&["SWIM"]) {
        Group::Swim
    } else if starts(&["RUN"]) {
        Group::Run
    } else if starts(&["WALK", "STRAFE"]) {
        Group::Walk
    } else if starts(&[
        "CROUCH",
        "UNCROUCH",
        "TURNCROUCH",
        "STAND_TO_KNEEL",
        "KNEEL",
    ]) {
        Group::Crouch
    } else if starts(&["TURN"]) || has(&["TURNLEFT", "TURNRIGHT", "LOOK180"]) {
        Group::Turn
    } else if starts(&["THERMAL"]) {
        Group::Grenade
    } else if starts(&["MELEE"]) {
        Group::Fists
    } else if matches!(held, Held::Pistol | Held::Rifle) || starts(&["ATTACK", "WEAPON"]) {
        Group::Blaster
    } else if starts(&[
        "FORCE",
        "MINDTRICK",
        "TAVION",
        "ROSH",
        "RESISTPUSH",
        "SCEPTER",
    ]) {
        Group::Force
    } else if starts(&["SIT", "COWER", "MEDITATE"]) || has(&["TOSIT"]) {
        Group::Sit
    } else if let Some(letter) = style(body).and(body.chars().next()) {
        match letter {
            'P' | 'K' | 'V' | 'H' => Group::Block,
            _ => Group::Saber,
        }
    } else if starts(&["SABER", "SPIN", "ALORA", "LUNGE", "STABDOWN", "PULL_IMPALE"]) {
        Group::Saber
    } else if has(&[
        "TALK",
        "TAUNT",
        "GESTURE",
        "SIGNAL",
        "NOD",
        "SHAKE",
        "TILT",
        "SURRENDER",
        "VICTORY",
        "SHOWOFF",
    ]) || starts(&["BOW", "COME_ON"])
    {
        Group::Talk
    } else if starts(&[
        "CONSOLE",
        "BUTTON",
        "REACH",
        "TOSS",
        "DROPWEAP",
        "RAISEWEAP",
    ]) {
        Group::Use
    } else if starts(&["STAND"]) {
        Group::Stand
    } else {
        Group::Other
    };
    let gait = matches!(group, Group::Run | Group::Walk) || starts(&["CROUCH1WALK"]);
    Kind {
        group,
        held,
        gait,
        looped: loops,
        air: off_the_floor(group, body, &upper),
        staged: false,
    }
}

/// A clip of another skeleton, as its line in the list says.
pub fn modern(entry: &anim_retarget::list::Entry) -> Result<Kind, String> {
    fn named<T: serde::de::DeserializeOwned>(name: &str) -> Result<T, String> {
        serde_json::from_value(serde_json::Value::String(name.into())).map_err(|e| e.to_string())
    }
    let kind = kind(named(&entry.group)?, named(&entry.held)?);
    Ok(Kind {
        gait: entry.has("gait"),
        looped: entry.has("loop"),
        air: entry.has("air"),
        ..kind
    })
}

/// Whether Jedi Academy plays a clip away from a level floor.
fn off_the_floor(group: Group, body: &str, whole: &str) -> bool {
    let starts = |words: &[&str]| words.iter().any(|w| body.starts_with(w));
    let slope = whole.starts_with("LEGS_") && (body.contains("UP"));
    slope
        || body.ends_with("_AIR")
        || match group {
            Group::Flip => body != "FLIP_LAND",
            Group::Fall | Group::Climb | Group::Swim | Group::Ride => true,
            Group::Jump => !body.contains("LAND"),
            _ => {
                starts(&[
                    "JUMPATTACK6",
                    "JUMPATTACK7",
                    "JUMPFLIP",
                    "FORCELEAP",
                    "FORCELONGLEAP_START",
                    "FORCELONGLEAP_ATTACK",
                    "FJSS",
                    "A7_SOULCAL",
                    "FALLDEATH1",
                    "DEATH_FALLING",
                    "PULLED_INAIR",
                    "GRABBED",
                    "RELEASED",
                ]) && !body.ends_with("LAND")
            }
        }
}

/// The saber style in the name of a swing, a block or a return
/// (`A2_TL_BR`, `S6_S6__L`, `P7_S7_T_`).
fn style(body: &str) -> Option<u8> {
    let mut chars = body.chars();
    let letter = chars.next()?;
    let digit = chars.next()?.to_digit(10)?;
    (matches!(
        letter,
        'A' | 'B' | 'D' | 'S' | 'T' | 'R' | 'P' | 'K' | 'V' | 'H'
    ) && chars.next() == Some('_'))
    .then_some(digit as u8)
    .filter(|d| (1..=7).contains(d))
}
