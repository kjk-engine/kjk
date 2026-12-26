//! Routine calls made a program without a script of the game's
//! (`script_ncs::asm`): the launcher's probes, and the calls a tool queues
//! in a save for its scripts to run as it loads (the save editor's party
//! changes: a companion made and joined by the routines the games' own
//! scripts call, `make_npc` and all).
//!
//! A queued run is a pending script (`State::pending`) whose name is
//! `QUEUED` and the calls written out (`queued`); no resref holds a `:`,
//! so none is taken for a script of the game's. Its program is assembled
//! from the level's routine catalogue when it runs (`read`).

use fmt_odyssey::ncs::{Const, Ncs, Op};
use script_ncs::Catalog;

/// A step of a program: an op, or a routine called with its arguments
/// already pushed (the last argument first).
#[derive(Debug, Clone)]
pub enum Call {
    Op(Op),
    Routine(&'static str, u8),
}

pub fn int(v: i32) -> Call {
    Call::Op(Op::Const(Const::Int(v)))
}

pub fn float(v: f32) -> Call {
    Call::Op(Op::Const(Const::Float(v)))
}

pub fn text(v: &str) -> Call {
    Call::Op(Op::Const(Const::String(v.as_bytes().to_vec())))
}

/// `OBJECT_SELF`.
pub fn me() -> Call {
    Call::Op(Op::Const(Const::Object(0)))
}

/// `GetObjectByTag(tag, nth)`.
pub fn by_tag(tag: &str, nth: i32) -> Vec<Call> {
    vec![int(nth), text(tag), Call::Routine("GetObjectByTag", 2)]
}

/// A program that runs `calls` in order and returns.
pub fn program(catalog: &Catalog, calls: &[Vec<Call>]) -> Result<Ncs, String> {
    assemble(
        catalog,
        calls.iter().flatten().map(|call| match call {
            Call::Op(op) => Step::Op(op.clone()),
            Call::Routine(name, args) => Step::Routine(name, *args),
        }),
    )
}

/// The start of a queued run's name.
pub const QUEUED: &str = "kjk:";

/// The queued call that removes a companion from the party and dismisses its
/// creature (`Step::dismiss_member`).
pub const DISMISS: &str = "DismissPartyMember";

/// Queues `DISMISS` for companion `npc` (`Save::queue_party`).
pub fn dismiss(npc: u8) -> Result<String, String> {
    queued(&[vec![int(i32::from(npc)), Call::Routine(DISMISS, 1)]])
}

/// Companion `npc` named by a queued `DISMISS` run; `None` for any other.
pub fn dismissed(name: &str) -> Option<u8> {
    let steps = steps(name)?.ok()?;
    match steps.as_slice() {
        [Queued::Int(npc), Queued::Routine(routine, 1)] if routine == DISMISS => {
            u8::try_from(*npc).ok()
        }
        _ => None,
    }
}

/// The queued call that makes the creatures of a mod's encounter around the character that runs
/// it (`Step::encounter`).
const ENCOUNTER: &str = "MakeEncounter";

/// The creatures that a mod asked for: the mod, each template with its number of creatures, and
/// how far from the character they can appear, in metres.
#[derive(Debug, Clone, PartialEq)]
pub struct Encounter {
    pub mod_id: String,
    pub creatures: Vec<(String, u8)>,
    pub range_m: f32,
}

/// Queues the creatures of a mod's encounter. The character that runs it is in the middle.
pub fn encounter(asked: &Encounter) -> Result<String, String> {
    let mut step = vec![text(&asked.mod_id), float(asked.range_m)];
    for (template, count) in &asked.creatures {
        step.extend([text(template), int(i32::from(*count))]);
    }
    step.push(Call::Routine(ENCOUNTER, step.len() as u8));
    queued(&[step])
}

/// What a run that `encounter` queued makes. It is `None` for any other run.
pub fn encountered(name: &str) -> Option<Encounter> {
    let steps = steps(name)?.ok()?;
    let [
        Queued::Text(mod_id),
        Queued::Float(range_m),
        creatures @ ..,
        Queued::Routine(routine, _),
    ] = steps.as_slice()
    else {
        return None;
    };
    if routine != ENCOUNTER {
        return None;
    }
    let creature = |pair: &[Queued]| match pair {
        [Queued::Text(template), Queued::Int(count)] => {
            Some((template.clone(), u8::try_from(*count).ok()?))
        }
        _ => None,
    };
    Some(Encounter {
        mod_id: mod_id.clone(),
        creatures: creatures.chunks(2).map(creature).collect::<Option<_>>()?,
        range_m: *range_m,
    })
}

/// A step of a queued run as its name writes it.
#[derive(Debug, Clone, PartialEq)]
pub enum Queued {
    Int(i32),
    Float(f32),
    Text(String),
    Object(i32),
    Routine(String, u8),
}

/// `calls` as a queued run's name: constants and routines only (no other
/// op), texts without spaces (templates and tags).
pub fn queued(calls: &[Vec<Call>]) -> Result<String, String> {
    let mut name = QUEUED.to_string();
    for (n, call) in calls.iter().flatten().enumerate() {
        if n > 0 {
            name.push(' ');
        }
        let token = match call {
            Call::Routine(routine, args) => format!("{routine}/{args}"),
            Call::Op(Op::Const(Const::Int(v))) => format!("i{v}"),
            Call::Op(Op::Const(Const::Float(v))) => format!("f{v}"),
            Call::Op(Op::Const(Const::Object(v))) => format!("o{v}"),
            Call::Op(Op::Const(Const::String(bytes))) => {
                let text = String::from_utf8(bytes.clone()).map_err(|_| "a text not UTF-8")?;
                if text.contains(char::is_whitespace) {
                    return Err(format!("{text:?}: a queued text holds no space"));
                }
                format!("s{text}")
            }
            Call::Op(op) => return Err(format!("{op:?}: only constants and routines queue")),
        };
        name.push_str(&token);
    }
    Ok(name)
}

/// The steps of queued run `name`; `None` when it is not one.
pub fn steps(name: &str) -> Option<Result<Vec<Queued>, String>> {
    let rest = name.strip_prefix(QUEUED)?;
    let step = |token: &str| -> Result<Queued, String> {
        let bad = || format!("{token:?}: not a queued step");
        if let Some((routine, args)) = token.split_once('/') {
            return Ok(Queued::Routine(
                routine.to_string(),
                args.parse().map_err(|_| bad())?,
            ));
        }
        let (kind, value) = token.split_at_checked(1).ok_or_else(bad)?;
        Ok(match kind {
            "i" => Queued::Int(value.parse().map_err(|_| bad())?),
            "f" => Queued::Float(value.parse().map_err(|_| bad())?),
            "o" => Queued::Object(value.parse().map_err(|_| bad())?),
            "s" => Queued::Text(value.to_string()),
            _ => return Err(bad()),
        })
    };
    Some(
        rest.split(' ')
            .filter(|token| !token.is_empty())
            .map(step)
            .collect(),
    )
}

/// Queued run `name`'s program, assembled from `catalog`; `None` when it
/// is not one.
pub fn read(name: &str, catalog: &Catalog) -> Option<Result<Ncs, String>> {
    let steps = match steps(name)? {
        Ok(steps) => steps,
        Err(why) => return Some(Err(why)),
    };
    let op = |constant| Step::Op(Op::Const(constant));
    Some(assemble(
        catalog,
        steps.iter().map(|step| match step {
            Queued::Int(v) => op(Const::Int(*v)),
            Queued::Float(v) => op(Const::Float(*v)),
            Queued::Object(v) => op(Const::Object(*v)),
            Queued::Text(v) => op(Const::String(v.as_bytes().to_vec())),
            Queued::Routine(name, args) => Step::Routine(name, *args),
        }),
    ))
}

/// An op, or a routine by name with its argument count.
enum Step<'a> {
    Op(Op),
    Routine(&'a str, u8),
}

fn assemble<'a>(catalog: &Catalog, steps: impl Iterator<Item = Step<'a>>) -> Result<Ncs, String> {
    let mut asm = script_ncs::asm::Asm::default();
    for step in steps {
        match step {
            Step::Op(op) => {
                asm.op(op);
            }
            Step::Routine(name, args) => {
                let own = || script_ncs::kjk::catalog().routine_named(name);
                let routine = catalog
                    .routine_named(name)
                    .or_else(own)
                    .ok_or(format!("{name}: not in nwscript.nss"))?;
                asm.op(Op::Action {
                    routine: routine.id,
                    args,
                });
            }
        }
    }
    asm.op(Op::Retn);
    Ok(asm.build())
}
