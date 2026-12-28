//! The functions of `kjk.faction@1` for scripts. They have the same names as for WASM modules
//! (`mod_abi::faction`).
//!
//! A faction is its id, such as `"my_mod:faction/guild"`. An owner is what it is for the other
//! functions (`crate::campaign`).

use rhai::{Array, Dynamic, Engine, Map};
use sim_core::campaign::{Owner, Request};
use sim_core::faction::{Agreement, AgreementKind, Ends, FactionRequest, Factions, Regard};
use sim_core::{InternId, SimId};

use crate::bridge::{charge, require_cap, rhai_err, u32_arg};
use crate::campaign::{Answer, ask, campaign, maybe, owner_of, paid, row, whole};
use crate::limits::MAX_ARRAY_SIZE;
use crate::module::ScriptCaps;

/// The names of all functions, for the error of a script that has not declared the capability.
pub(crate) const NAMES: [&str; 28] = [
    "faction_reputation",
    "faction_relation",
    "faction_rank",
    "list_actor_factions",
    "relation_of",
    "may_hurt",
    "list_agreements",
    "read_wanted",
    "read_group",
    "add_reputation",
    "add_fame",
    "add_infamy",
    "pardon",
    "set_faction_relation",
    "set_faction_rank",
    "add_faction_membership",
    "remove_faction_membership",
    "start_agreement",
    "end_agreement",
    "set_wanted",
    "clear_wanted",
    "set_group",
    "set_safe_zone",
    "set_protected",
    "set_disguise",
    "clear_disguise",
    "create_faction",
    "remove_faction",
];

fn require(fn_name: &str) -> Answer<()> {
    require_cap(
        |caps| caps.faction,
        fn_name,
        mod_abi::faction::FACTION_CAPABILITY,
    )
}

/// Gives the functions to a script engine whose mod has the capability.
pub(crate) fn register(engine: &mut Engine, caps: ScriptCaps) {
    if !caps.faction {
        return;
    }
    register_reads(engine);
    engine.register_fn(
        "add_reputation",
        |of: Dynamic, faction: &str, fame: i64, infamy: i64| {
            require("add_reputation")?;
            asks(FactionRequest::Reputation {
                of: owner_of(&of)?,
                faction: InternId::of(faction),
                fame: change(fame)?,
                infamy: change(infamy)?,
            })
        },
    );
    engine.register_fn("add_fame", |of: Dynamic, faction: &str, fame: i64| {
        require("add_fame")?;
        asks(FactionRequest::Reputation {
            of: owner_of(&of)?,
            faction: InternId::of(faction),
            fame: change(fame)?,
            infamy: 0,
        })
    });
    engine.register_fn("add_infamy", |of: Dynamic, faction: &str, infamy: i64| {
        require("add_infamy")?;
        asks(FactionRequest::Reputation {
            of: owner_of(&of)?,
            faction: InternId::of(faction),
            fame: 0,
            infamy: change(infamy)?,
        })
    });
    engine.register_fn("pardon", |of: Dynamic, faction: &str| {
        require("pardon")?;
        asks(FactionRequest::Pardon {
            of: owner_of(&of)?,
            faction: InternId::of(faction),
        })
    });
    engine.register_fn("set_faction_relation", |a: &str, b: &str, to: i64| {
        require("set_faction_relation")?;
        asks(FactionRequest::Relation {
            factions: [a, b].map(InternId::of),
            to: short(to, "a relation")?,
        })
    });
    engine.register_fn("set_faction_rank", |who: i64, faction: &str, rank: i64| {
        require("set_faction_rank")?;
        asks(FactionRequest::Rank {
            who: person(who)?,
            faction: InternId::of(faction),
            rank: short(rank, "a rank")?,
        })
    });
    engine.register_fn(
        "add_faction_membership",
        |who: i64, faction: &str, rank: i64| {
            require("add_faction_membership")?;
            asks(FactionRequest::Join {
                who: person(who)?,
                faction: InternId::of(faction),
                rank: short(rank, "a rank")?,
            })
        },
    );
    engine.register_fn("remove_faction_membership", |who: i64, faction: &str| {
        require("remove_faction_membership")?;
        asks(FactionRequest::Leave {
            who: person(who)?,
            faction: InternId::of(faction),
        })
    });
    engine.register_fn(
        "start_agreement",
        |number: i64, kind: &str, a: Dynamic, b: Dynamic| {
            start_agreement(number, kind, (&a, &b), &Map::new())
        },
    );
    engine.register_fn(
        "start_agreement",
        |number: i64, kind: &str, a: Dynamic, b: Dynamic, ends: Map| {
            start_agreement(number, kind, (&a, &b), &ends)
        },
    );
    engine.register_fn("end_agreement", |number: i64| {
        require("end_agreement")?;
        let number = u32_arg(number, "the number of an agreement")?;
        asks(FactionRequest::End { number })
    });
    engine.register_fn("set_wanted", |of: Dynamic, faction: &str, bounty: i64| {
        require("set_wanted")?;
        wanted(&of, faction, Some(u32_arg(bounty, "a bounty")?))
    });
    engine.register_fn("clear_wanted", |of: Dynamic, faction: &str| {
        require("clear_wanted")?;
        wanted(&of, faction, None)
    });
    engine.register_fn("set_group", |who: i64, group: i64| {
        require("set_group")?;
        asks(FactionRequest::Group {
            who: person(who)?,
            group: u32_arg(group, "a group")?,
        })
    });
    engine.register_fn("set_safe_zone", |who: i64, metres: i64| {
        require("set_safe_zone")?;
        asks(FactionRequest::SafeZone {
            at: person(who)?,
            metres: u32_arg(metres, "the size of a safe zone")?,
        })
    });
    engine.register_fn("set_protected", |who: i64, on: bool| {
        require("set_protected")?;
        let who = person(who)?;
        asks(FactionRequest::Protect { who, on })
    });
    engine.register_fn("set_disguise", |who: i64, faction: &str| {
        require("set_disguise")?;
        asks(FactionRequest::Disguise {
            who: person(who)?,
            faction: Some(InternId::of(faction)),
        })
    });
    engine.register_fn("clear_disguise", |who: i64| {
        require("clear_disguise")?;
        asks(FactionRequest::Disguise {
            who: person(who)?,
            faction: None,
        })
    });
    engine.register_fn("create_faction", |id: &str, title: &str, like: &str| {
        require("create_faction")?;
        asks(FactionRequest::Create {
            id: id.to_string(),
            title: title.to_string(),
            like: InternId::of(like),
        })
    });
    engine.register_fn("remove_faction", |faction: &str| {
        require("remove_faction")?;
        let faction = InternId::of(faction);
        asks(FactionRequest::Remove { faction })
    });
}

fn register_reads(engine: &mut Engine) {
    engine.register_fn("faction_reputation", |of: Dynamic, faction: &str| {
        require("faction_reputation")?;
        let (of, faction) = (owner_of(&of)?, InternId::of(faction));
        let found = factions(|all| all.reputation(of, faction))?;
        charge(2)?;
        Answer::Ok(row([
            ("fame", whole(found.fame)),
            ("infamy", whole(found.infamy)),
        ]))
    });
    engine.register_fn("faction_relation", |a: &str, b: &str| {
        require("faction_relation")?;
        let (a, b) = (InternId::of(a), InternId::of(b));
        let found = factions(|all| all.relation(a, b))?;
        Answer::Ok(found.map_or(Dynamic::UNIT, whole))
    });
    engine.register_fn("faction_rank", |who: i64, faction: &str| {
        require("faction_rank")?;
        let (who, faction) = (person(who)?, InternId::of(faction));
        let all = factions(|all| all.memberships(who))?;
        let found = all.iter().find(|member| member.faction == faction);
        Answer::Ok(found.map_or(Dynamic::UNIT, |member| whole(member.rank)))
    });
    engine.register_fn("list_actor_factions", |who: i64| {
        require("list_actor_factions")?;
        let who = person(who)?;
        let rows = factions(|all| {
            let members = all.memberships(who).into_iter();
            let rows = members.map(|member| {
                row([
                    ("faction", id(all, member.faction)),
                    ("rank", whole(member.rank)),
                ])
            });
            rows.collect::<Array>()
        })?;
        paid(rows)
    });
    engine.register_fn("relation_of", |a: i64, b: i64| {
        require("relation_of")?;
        let (a, b) = (person(a)?, person(b)?);
        let word = |regard| match regard {
            Regard::Itself => "itself",
            Regard::Friend => "friend",
            Regard::Neutral => "neutral",
            Regard::Enemy => "enemy",
        };
        let found = factions(|all| all.regard(a, b))?.map(word);
        Answer::Ok(found.map_or(Dynamic::UNIT, |word| Dynamic::from(word.to_string())))
    });
    engine.register_fn("may_hurt", |a: i64, b: i64| {
        require("may_hurt")?;
        let (a, b) = (person(a)?, person(b)?);
        let found = factions(|all| all.may_hurt(a, b))?;
        Answer::Ok(found.map_or(Dynamic::UNIT, Dynamic::from))
    });
    engine.register_fn("list_agreements", |of: Dynamic| {
        require("list_agreements")?;
        let of = owner_of(&of)?;
        let rows = factions(|all| {
            let found = all.agreements(of).into_iter().take(MAX_ARRAY_SIZE);
            let rows = found.map(|(by, agreement)| {
                let [a, b] = agreement.sides.map(|side| side_text(all, side));
                let ends = agreement.ends;
                row([
                    ("by", Dynamic::from(by)),
                    ("number", whole(agreement.number)),
                    ("kind", Dynamic::from(agreement.kind.word().to_string())),
                    ("side_a", a),
                    ("side_b", b),
                    ("seconds", maybe(ends.seconds)),
                    ("metres", maybe(ends.distance_mm.map(|most| most / 1000))),
                    ("health_percent", maybe(ends.health_percent.map(u32::from))),
                ])
            });
            rows.collect::<Array>()
        })?;
        paid(rows)
    });
    engine.register_fn("read_wanted", |of: Dynamic, faction: &str| {
        require("read_wanted")?;
        let (of, faction) = (owner_of(&of)?, InternId::of(faction));
        Answer::Ok(maybe(factions(|all| all.wanted(of, faction))?))
    });
    engine.register_fn("read_group", |who: i64| {
        require("read_group")?;
        let who = person(who)?;
        Answer::Ok(maybe(factions(|all| all.group(who))?))
    });
}

/// What `read` finds about the factions.
fn factions<R>(read: impl FnOnce(&dyn Factions) -> R) -> Answer<R> {
    let found = campaign(|campaign| campaign.factions().map(read))?;
    found.ok_or_else(|| rhai_err("this function of the script cannot see the factions"))
}

fn asks(request: FactionRequest) -> Answer<()> {
    ask(Request::Faction(request))
}

fn person(who: i64) -> Answer<SimId> {
    Ok(SimId(u32_arg(who, "who")?))
}

fn change(by: i64) -> Answer<i32> {
    i32::try_from(by).map_err(|_| rhai_err("the change is too large"))
}

fn short(number: i64, name: &str) -> Answer<i16> {
    i16::try_from(number).map_err(|_| rhai_err(format!("{name} is from -32768 to 32767")))
}

fn wanted(of: &Dynamic, faction: &str, bounty: Option<u32>) -> Answer<()> {
    asks(FactionRequest::Wanted {
        of: owner_of(of)?,
        faction: InternId::of(faction),
        bounty,
    })
}

/// The id of a faction, or nothing when it does not exist any more.
fn id(all: &dyn Factions, faction: InternId) -> Dynamic {
    all.name(faction).map_or(Dynamic::UNIT, Dynamic::from)
}

/// An owner as the functions of scripts read it (`crate::campaign`).
fn side_text(all: &dyn Factions, side: Owner) -> Dynamic {
    match side {
        Owner::Holder(who) => whole(who.0),
        Owner::Character(who) => Dynamic::from(format!("character:{}", who.0)),
        Owner::Group(group) => Dynamic::from(format!("group:{group}")),
        Owner::Faction(faction) => match all.name(faction) {
            Some(name) => Dynamic::from(format!("faction:{name}")),
            None => Dynamic::UNIT,
        },
        Owner::World => Dynamic::from("world".to_string()),
    }
}

/// `ends` can have `seconds`, `metres` and `health_percent`.
fn start_agreement(
    number: i64,
    kind: &str,
    (a, b): (&Dynamic, &Dynamic),
    ends: &Map,
) -> Answer<()> {
    require("start_agreement")?;
    let known = ["seconds", "metres", "health_percent"];
    if let Some(name) = ends.keys().find(|name| !known.contains(&name.as_str())) {
        return Err(rhai_err(format!(
            "an agreement has no end {name:?}. It has \"seconds\", \"metres\" and \"health_percent\""
        )));
    }
    let number_of = |name: &str| -> Answer<Option<u32>> {
        let value = ends.get(name).map(|value| value.as_int());
        let value = value
            .transpose()
            .map_err(|_| rhai_err(format!("{name:?} is a whole number")))?;
        let value = value.map(|value| u32_arg(value, name)).transpose()?;
        Ok(value.filter(|value| *value > 0))
    };
    let kind = AgreementKind::of_word(kind).ok_or_else(|| {
        let words = AgreementKind::WORDS.join(", ");
        rhai_err(format!(
            "there is no agreement {kind:?}. The kinds are {words}"
        ))
    })?;
    let percent = number_of("health_percent")?;
    if percent.is_some_and(|percent| percent > 100) {
        return Err(rhai_err("\"health_percent\" is at most 100"));
    }
    asks(FactionRequest::Start(Agreement {
        number: u32_arg(number, "the number of an agreement")?,
        kind,
        sides: [owner_of(a)?, owner_of(b)?],
        ends: Ends {
            seconds: number_of("seconds")?,
            distance_mm: number_of("metres")?.map(|metres| metres.saturating_mul(1000)),
            health_percent: percent.and_then(|percent| u8::try_from(percent).ok()),
        },
    }))
}
