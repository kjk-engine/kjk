//! The functions of `kjk.interact@1` for scripts. They have the same names as for WASM modules
//! (`mod_abi::interact`).

use rhai::{Array, Dynamic, Engine, Map};
use sim_core::campaign::Request;
use sim_core::interact::{
    FaintLeft, InteractRequest, MOST_NEAR, MOST_NEAR_METRES, PairFacing, PairedMove, actor_state,
    hold_flags, millimetres,
};
use sim_core::{InternId, SimId};

use crate::bridge::{charge, require_cap, rhai_err, u32_arg, with_cx_ref};
use crate::campaign::{Answer, Described, ask, campaign, decimal, has, maybe, number, row, whole};
use crate::module::ScriptCaps;

/// The names of all functions, for the error of a script that has not declared the capability.
pub(crate) const NAMES: [&str; 11] = [
    "read_actor_hold",
    "read_actor_state",
    "has_noticed",
    "list_near",
    "begin_paired_action",
    "cancel_actor_lock",
    "set_unconscious",
    "wake_actor",
    "set_stealth",
    "emit_noise",
    "deal_blow",
];

/// The words for what a move does to its characters, in the order of the bits of `hold_flags`.
const FLAGS: [(&str, u16); 5] = [
    ("lock_move", hold_flags::LOCK_MOVE),
    ("lock_turn", hold_flags::LOCK_TURN),
    ("invulnerable", hold_flags::INVULNERABLE),
    ("break_on_damage", hold_flags::BREAK_ON_DAMAGE),
    ("silent", hold_flags::SILENT),
];

fn require(fn_name: &str) -> Answer<()> {
    require_cap(
        |caps| caps.interact,
        fn_name,
        mod_abi::interact::INTERACT_CAPABILITY,
    )
}

/// Gives the functions to a script engine whose mod has the capability.
pub(crate) fn register(engine: &mut Engine, caps: ScriptCaps) {
    if !caps.interact {
        return;
    }
    engine.register_fn("read_actor_hold", read_actor_hold);
    engine.register_fn("read_actor_state", read_actor_state);
    engine.register_fn("has_noticed", |who: i64, other: i64| {
        require("has_noticed")?;
        let (who, other) = (person(who)?, person(other)?);
        campaign(|campaign| campaign.has_noticed(who, other))
    });
    engine.register_fn("list_near", |who: i64, radius: Dynamic| {
        require("list_near")?;
        let radius = number(&radius, "the radius")?;
        if !(0.0..=MOST_NEAR_METRES).contains(&radius) {
            return Err(rhai_err("the radius is no length up to 100 metres"));
        }
        let who = person(who)?;
        let all = campaign(|campaign| campaign.near(who, radius))?;
        let all = all.into_iter().take(MOST_NEAR);
        let all: Array = all.map(|who| whole(who.0)).collect();
        charge(all.len())?;
        Ok(all)
    });
    engine.register_fn("begin_paired_action", begin_paired_action);
    engine.register_fn("cancel_actor_lock", |who: i64| {
        require("cancel_actor_lock")?;
        asks(InteractRequest::Cancel { who: person(who)? })
    });
    engine.register_fn("set_unconscious", |who: i64, ms: i64, wakes: bool| {
        require("set_unconscious")?;
        asks(InteractRequest::Faint {
            who: person(who)?,
            // A duration of 0 means that the character does not wake by itself.
            duration_ms: Some(u32_arg(ms, "the duration")?).filter(|ms| *ms > 0),
            wakes_on_damage: wakes,
        })
    });
    engine.register_fn("wake_actor", |who: i64| {
        require("wake_actor")?;
        asks(InteractRequest::Wake { who: person(who)? })
    });
    engine.register_fn("set_stealth", |who: i64, enabled: bool, force: bool| {
        require("set_stealth")?;
        asks(InteractRequest::Stealth {
            who: person(who)?,
            enabled,
            force,
        })
    });
    engine.register_fn(
        "emit_noise",
        |source: i64, x: Dynamic, y: Dynamic, z: Dynamic, radius: Dynamic| {
            require("emit_noise")?;
            let at = [number(&x, "x")?, number(&y, "y")?, number(&z, "z")?];
            let radius = number(&radius, "the radius")?;
            let radius = millimetres([radius]).and_then(|[mm]| u32::try_from(mm).ok());
            asks(InteractRequest::Noise {
                source: person(source)?,
                at_mm: millimetres(at).ok_or_else(|| rhai_err("the place is too far away"))?,
                radius_mm: radius.ok_or_else(|| rhai_err("the radius is no length"))?,
            })
        },
    );
    engine.register_fn(
        "deal_blow",
        |by: i64, to: i64, damage: i64, silent: bool| {
            require("deal_blow")?;
            asks(InteractRequest::Blow {
                by: person(by)?,
                to: person(to)?,
                damage: u32_arg(damage, "the damage")?,
                is_silent: silent,
            })
        },
    );
}

fn asks(request: InteractRequest) -> Answer<()> {
    ask(Request::Interact(request))
}

fn person(who: i64) -> Answer<SimId> {
    Ok(SimId(u32_arg(who, "who")?))
}

/// What holds a character: nothing when it is free and awake, or when it does not exist.
fn read_actor_hold(who: i64) -> Answer<Dynamic> {
    require("read_actor_hold")?;
    let who = person(who)?;
    let hold = campaign(|campaign| campaign.hold_of(who))?;
    let Some(hold) = hold.filter(|hold| hold.is_bound()) else {
        return Ok(Dynamic::UNIT);
    };
    let own = with_cx_ref(|cx| InternId::of(cx.mod_id()))?;
    let flags = FLAGS.iter().filter(|(_, bit)| hold.flags & bit != 0);
    let flags = flags.map(|(word, _)| Dynamic::from((*word).to_string()));
    let faint_left = match hold.faint {
        Some(FaintLeft::Ms(left)) => Some(left),
        Some(FaintLeft::UntilWoken) | None => None,
    };
    Ok(row([
        ("partner", maybe(hold.partner.map(|partner| partner.0))),
        ("held", Dynamic::from(hold.of_mod.is_some())),
        ("hold_left_ms", Dynamic::from(i64::from(hold.hold_left_ms))),
        ("unconscious", Dynamic::from(hold.faint.is_some())),
        ("unconscious_left_ms", maybe(faint_left)),
        ("flags", Dynamic::from_array(flags.collect())),
        ("is_mine", Dynamic::from(hold.of_mod == Some(own))),
    ]))
}

/// Where a character is and how it is: nothing when it does not exist.
fn read_actor_state(who: i64) -> Answer<Dynamic> {
    require("read_actor_state")?;
    let who = person(who)?;
    let Some(found) = campaign(|campaign| campaign.actor_state(who))? else {
        return Ok(Dynamic::UNIT);
    };
    let state = found.state;
    Ok(row([
        ("x", decimal(found.at_m[0])),
        ("y", decimal(found.at_m[1])),
        ("z", decimal(found.at_m[2])),
        ("yaw", decimal(found.yaw_deg)),
        ("vitality", whole(found.vitality)),
        ("most_vitality", whole(found.most_vitality)),
        ("alive", has(state, actor_state::ALIVE)),
        ("unconscious", has(state, actor_state::UNCONSCIOUS)),
        ("held", has(state, actor_state::HELD)),
        ("stealth", has(state, actor_state::STEALTH)),
        ("in_combat", has(state, actor_state::IN_COMBAT)),
        ("protected", has(state, actor_state::PROTECTED)),
        ("droid", has(state, actor_state::DROID)),
        ("beast", has(state, actor_state::BEAST)),
    ]))
}

/// Begins the move that `action` describes. `actor`, `target` and `duration_ms` are needed.
fn begin_paired_action(action: Map) -> Answer<()> {
    require("begin_paired_action")?;
    const KNOWN: [&str; 10] = [
        "actor",
        "target",
        "duration_ms",
        "forward",
        "left",
        "up",
        "facing",
        "actor_animation",
        "target_animation",
        "flags",
    ];
    let action = Described::new(action, "a move of two characters", &KNOWN)?;
    let needed = ["actor", "target", "duration_ms"];
    if let Some(name) = needed.iter().find(|name| !action.has(name)) {
        return Err(rhai_err(format!("a move of two characters needs `{name}`")));
    }
    let word = action.text("facing")?;
    let facing = match word.as_str() {
        "" => Some(PairFacing::EachOther),
        word => PairFacing::of_word(word),
    };
    let facing = facing.ok_or_else(|| {
        let words = PairFacing::WORDS.join(", ");
        rhai_err(format!("there is no facing {word:?}. There are {words}"))
    })?;
    let offset = [
        action.decimal("forward")?,
        action.decimal("left")?,
        action.decimal("up")?,
    ];
    asks(InteractRequest::Begin(PairedMove {
        actors: [
            SimId(action.whole("actor")?),
            SimId(action.whole("target")?),
        ],
        offset_mm: millimetres(offset).ok_or_else(|| rhai_err("the place is too far away"))?,
        facing,
        duration_ms: action.whole("duration_ms")?,
        animations: [
            action.text("actor_animation")?,
            action.text("target_animation")?,
        ],
        flags: flags_of(&action.list("flags")?)?,
    }))
}

fn flags_of(words: &Array) -> Answer<u16> {
    words.iter().try_fold(0, |all, word| {
        let text = word.read_lock::<rhai::ImmutableString>();
        let found = text.and_then(|text| FLAGS.iter().find(|(name, _)| *name == text.as_str()));
        let (_, bit) = found.ok_or_else(|| {
            let known: Vec<&str> = FLAGS.iter().map(|(name, _)| *name).collect();
            let known = known.join(", ");
            rhai_err(format!("a move has no flag {word}. The flags are {known}"))
        })?;
        Ok(all | bit)
    })
}
