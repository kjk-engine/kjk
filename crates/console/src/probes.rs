//! The script parser's checks for `roll` and `cut` (`kjk sim probes --only
//! "script rolls"`).

use crate::script::{Command, parse};

type Checks = Vec<(&'static str, Result<String, String>)>;

/// A roll is cut before the script ends, one at a time, with no film inside
/// it. A clip and a recording count the game's time, which the roll moves on
/// steadily, and leave its clock alone.
fn rolls() -> Result<String, String> {
    let mut wrong = Vec::new();
    match parse("roll hud 60fps; wait 30f; cut; quit") {
        Ok(ok)
            if matches!(ok[0], Command::Roll { fps: 60, .. }) && matches!(ok[2], Command::Cut) => {}
        other => wrong.push(format!("a cut roll parsed as {other:?}")),
    }
    let refused = [
        (
            "roll hud 60fps; wait 30f",
            "a roll needs a cut before the script ends",
        ),
        ("roll hud 60fps; quit", "cut the roll first"),
        (
            "roll a 60fps; roll b 60fps; cut",
            "a roll is rolling already: cut it first",
        ),
        ("cut", "no roll is rolling"),
        (
            "roll a 60fps; film 2s b 30fps; cut",
            "cut the roll before another film",
        ),
        (
            "roll a 60fps; film 2s b; cut",
            "cut the roll before another film",
        ),
    ];
    for (script, reason) in refused {
        match parse(script) {
            Err(error) if error.reason == reason => {}
            Err(error) => wrong.push(format!("{script}: refused with \"{}\"", error.reason)),
            Ok(_) => wrong.push(format!("{script}: accepted")),
        }
    }
    if parse("roll hud 8fps; cut").is_ok() {
        wrong.push("8fps is below the least rate, but was accepted".into());
    }
    let accepted = [
        "roll a 60fps; clip c 1; cut",
        "roll a 60fps; record r 0 1; cut",
    ];
    for script in accepted {
        if let Err(error) = parse(script) {
            wrong.push(format!("{script}: refused with \"{}\"", error.reason));
        }
    }
    match wrong.is_empty() {
        true => Ok(format!("{} scripts", 2 + refused.len() + accepted.len())),
        false => Err(wrong.join("; ")),
    }
}

pub fn probes() -> Checks {
    vec![("a roll is cut before the script ends", rolls())]
}
