//! The functions of `kjk.faction@1` that a module can import (`mod_abi::faction`).

use mod_abi::campaign::FUEL_REQUEST;
use mod_abi::faction::{
    AgreementRow, FACTION_MODULE, IMPORT_ADD_REPUTATION, IMPORT_CLEAR_DISGUISE,
    IMPORT_CLEAR_WANTED, IMPORT_CREATE_FACTION, IMPORT_END_AGREEMENT, IMPORT_JOIN, IMPORT_LEAVE,
    IMPORT_LIST_AGREEMENTS, IMPORT_LIST_FACTIONS, IMPORT_MAY_HURT, IMPORT_PARDON, IMPORT_RANK,
    IMPORT_READ_GROUP, IMPORT_READ_WANTED, IMPORT_RELATION, IMPORT_RELATION_OF,
    IMPORT_REMOVE_FACTION, IMPORT_REPUTATION, IMPORT_SET_DISGUISE, IMPORT_SET_GROUP,
    IMPORT_SET_PROTECTED, IMPORT_SET_RANK, IMPORT_SET_RELATION, IMPORT_SET_SAFE_ZONE,
    IMPORT_SET_WANTED, IMPORT_START_AGREEMENT, MOST_FACTION_NAME_BYTES, MemberRow,
};
use mod_abi::interop::FUEL_READ;
use mod_abi::wasm::{SIM_ERR_INVALID_CMD, SIM_ERR_NOT_FOUND, SIM_ERR_UNAVAILABLE};
use sim_core::campaign::Request;
use sim_core::faction::{Agreement, FactionRequest, Factions};
use sim_core::{InternId, SimId};
use wasmparser::ValType;
use wasmtime::Linker;

use crate::campaign::{answer_rows, ask, campaign, owner};
use crate::cold::{C, answer, read, text, with_cx, write};
use crate::guest::Limits;

const I: ValType = ValType::I32;
const L: ValType = ValType::I64;

/// Every function with its parameters. All of them give an `i32`.
pub(crate) const IMPORTS: [(&str, &str, &[ValType]); 26] = [
    (FACTION_MODULE, IMPORT_REPUTATION, &[I, L, L]),
    (FACTION_MODULE, IMPORT_RELATION, &[L, L, I]),
    (FACTION_MODULE, IMPORT_RANK, &[I, L, I]),
    (FACTION_MODULE, IMPORT_LIST_FACTIONS, &[I; 3]),
    (FACTION_MODULE, IMPORT_RELATION_OF, &[I; 2]),
    (FACTION_MODULE, IMPORT_MAY_HURT, &[I; 2]),
    (FACTION_MODULE, IMPORT_LIST_AGREEMENTS, &[I, L, I, I, I]),
    (FACTION_MODULE, IMPORT_READ_WANTED, &[I, L, L]),
    (FACTION_MODULE, IMPORT_READ_GROUP, &[I; 1]),
    (FACTION_MODULE, IMPORT_ADD_REPUTATION, &[I, L, L, I, I]),
    (FACTION_MODULE, IMPORT_PARDON, &[I, L, L]),
    (FACTION_MODULE, IMPORT_SET_RELATION, &[L, L, I]),
    (FACTION_MODULE, IMPORT_SET_RANK, &[I, L, I]),
    (FACTION_MODULE, IMPORT_JOIN, &[I, L, I]),
    (FACTION_MODULE, IMPORT_LEAVE, &[I, L]),
    (FACTION_MODULE, IMPORT_START_AGREEMENT, &[I; 1]),
    (FACTION_MODULE, IMPORT_END_AGREEMENT, &[I; 1]),
    (FACTION_MODULE, IMPORT_SET_WANTED, &[I, L, L, I]),
    (FACTION_MODULE, IMPORT_CLEAR_WANTED, &[I, L, L]),
    (FACTION_MODULE, IMPORT_SET_GROUP, &[I; 2]),
    (FACTION_MODULE, IMPORT_SET_SAFE_ZONE, &[I; 2]),
    (FACTION_MODULE, IMPORT_SET_PROTECTED, &[I; 2]),
    (FACTION_MODULE, IMPORT_SET_DISGUISE, &[I, L]),
    (FACTION_MODULE, IMPORT_CLEAR_DISGUISE, &[I; 1]),
    (FACTION_MODULE, IMPORT_CREATE_FACTION, &[I, I, I, I, L]),
    (FACTION_MODULE, IMPORT_REMOVE_FACTION, &[L; 1]),
];

/// Gives the functions to every module that imports them.
pub(crate) fn register(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    reads(linker)?;
    standing(linker)?;
    agreements(linker)?;
    protection(linker)?;
    made(linker)
}

/// What `read` finds about the factions.
fn factions<R>(caller: &mut C<'_>, read: impl FnOnce(&dyn Factions) -> R) -> Result<R, i32> {
    campaign(caller, |campaign| campaign.factions().map(read))?.ok_or(SIM_ERR_UNAVAILABLE)
}

fn asks(caller: &mut C<'_>, request: FactionRequest) -> Result<i32, i32> {
    ask(caller, Request::Faction(request))
}

const fn faction(number: i64) -> InternId {
    InternId(number as u64)
}

/// A rank or a relation.
fn short(number: i32) -> Result<i16, i32> {
    i16::try_from(number).map_err(|_| SIM_ERR_INVALID_CMD)
}

fn reads(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_REPUTATION,
        |mut caller: C<'_>, kind: i32, which: i64, of: i64| {
            answer(&mut caller, FUEL_READ, |caller| {
                let owner = owner(kind, which)?;
                let found = factions(caller, |all| all.reputation(owner, faction(of)))?;
                Ok(i32::from(found.fame) | i32::from(found.infamy) << 16)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_RELATION,
        |mut caller: C<'_>, a: i64, b: i64, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let found = factions(caller, |all| all.relation(faction(a), faction(b)))?;
                let relation = i32::from(found.ok_or(SIM_ERR_NOT_FOUND)?);
                write(caller, out, 4, &relation.to_le_bytes())?;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_RANK,
        |mut caller: C<'_>, who: i32, of: i64, out: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let all = factions(caller, |all| all.memberships(SimId(who as u32)))?;
                let found = all.iter().find(|member| member.faction == faction(of));
                let rank = i32::from(found.ok_or(SIM_ERR_NOT_FOUND)?.rank);
                write(caller, out, 4, &rank.to_le_bytes())?;
                Ok(0)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_LIST_FACTIONS,
        |mut caller: C<'_>, who: i32, out: i32, most: i32| {
            answer_rows(&mut caller, |caller| {
                let most = usize::try_from(most).map_err(|_| SIM_ERR_INVALID_CMD)?;
                let all = factions(caller, |all| all.memberships(SimId(who as u32)))?;
                let mut bytes = Vec::new();
                for member in all.iter().take(most) {
                    let row = MemberRow {
                        faction: member.faction.0,
                        rank: i32::from(member.rank),
                        reserved: 0,
                    };
                    bytes.extend(row.to_bytes());
                }
                write(caller, out, bytes.len() as i32, &bytes)?;
                Ok(((bytes.len() / MemberRow::BYTES) as i32, all.len()))
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_RELATION_OF,
        |mut caller: C<'_>, a: i32, b: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let (a, b) = (SimId(a as u32), SimId(b as u32));
                let found = factions(caller, |all| all.regard(a, b))?;
                Ok(found.ok_or(SIM_ERR_NOT_FOUND)? as i32)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_MAY_HURT,
        |mut caller: C<'_>, a: i32, b: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let (a, b) = (SimId(a as u32), SimId(b as u32));
                let found = factions(caller, |all| all.may_hurt(a, b))?;
                Ok(i32::from(found.ok_or(SIM_ERR_NOT_FOUND)?))
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_LIST_AGREEMENTS,
        |mut caller: C<'_>, kind: i32, which: i64, skip: i32, out: i32, most: i32| {
            answer_rows(&mut caller, |caller| {
                let owner = owner(kind, which)?;
                let skip = usize::try_from(skip).map_err(|_| SIM_ERR_INVALID_CMD)?;
                let most = usize::try_from(most).map_err(|_| SIM_ERR_INVALID_CMD)?;
                let all = factions(caller, |all| all.agreements(owner))?;
                let own = with_cx(caller, |cx| cx.mod_id().to_string());
                let own = own.ok_or(SIM_ERR_UNAVAILABLE)?;
                let mut bytes = Vec::new();
                for (by, agreement) in all.iter().skip(skip).take(most) {
                    bytes.extend(agreement.row(*by != own).to_bytes());
                }
                write(caller, out, bytes.len() as i32, &bytes)?;
                Ok(((bytes.len() / AgreementRow::BYTES) as i32, all.len()))
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_READ_WANTED,
        |mut caller: C<'_>, kind: i32, which: i64, of: i64| {
            answer(&mut caller, FUEL_READ, |caller| {
                let owner = owner(kind, which)?;
                let bounty = factions(caller, |all| all.wanted(owner, faction(of)))?;
                Ok(i32::try_from(bounty.ok_or(SIM_ERR_NOT_FOUND)?).unwrap_or(i32::MAX))
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_READ_GROUP,
        |mut caller: C<'_>, who: i32| {
            answer(&mut caller, FUEL_READ, |caller| {
                let group = factions(caller, |all| all.group(SimId(who as u32)))?;
                Ok(i32::try_from(group.ok_or(SIM_ERR_NOT_FOUND)?).unwrap_or(i32::MAX))
            })
        },
    )?;
    Ok(())
}

fn standing(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_ADD_REPUTATION,
        |mut caller: C<'_>, kind: i32, which: i64, of: i64, fame: i32, infamy: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Reputation {
                    of: owner(kind, which)?,
                    faction: faction(of),
                    fame,
                    infamy,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_PARDON,
        |mut caller: C<'_>, kind: i32, which: i64, of: i64| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Pardon {
                    of: owner(kind, which)?,
                    faction: faction(of),
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_SET_RELATION,
        |mut caller: C<'_>, a: i64, b: i64, to: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Relation {
                    factions: [faction(a), faction(b)],
                    to: short(to)?,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_SET_RANK,
        |mut caller: C<'_>, who: i32, of: i64, rank: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Rank {
                    who: SimId(who as u32),
                    faction: faction(of),
                    rank: short(rank)?,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_JOIN,
        |mut caller: C<'_>, who: i32, of: i64, rank: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Join {
                    who: SimId(who as u32),
                    faction: faction(of),
                    rank: short(rank)?,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_LEAVE,
        |mut caller: C<'_>, who: i32, of: i64| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Leave {
                    who: SimId(who as u32),
                    faction: faction(of),
                };
                asks(caller, request)
            })
        },
    )?;
    Ok(())
}

fn agreements(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_START_AGREEMENT,
        |mut caller: C<'_>, row: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let len = AgreementRow::BYTES;
                let bytes = read(caller, row, len as i32, len)?;
                let bytes = bytes.try_into().map_err(|_| SIM_ERR_INVALID_CMD)?;
                let agreement = Agreement::of_row(&AgreementRow::from_bytes(&bytes));
                let agreement = agreement.ok_or(SIM_ERR_INVALID_CMD)?;
                asks(caller, FactionRequest::Start(agreement))
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_END_AGREEMENT,
        |mut caller: C<'_>, number: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let number = number as u32;
                asks(caller, FactionRequest::End { number })
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_SET_WANTED,
        |mut caller: C<'_>, kind: i32, which: i64, of: i64, bounty: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let bounty = u32::try_from(bounty).map_err(|_| SIM_ERR_INVALID_CMD)?;
                let request = FactionRequest::Wanted {
                    of: owner(kind, which)?,
                    faction: faction(of),
                    bounty: Some(bounty),
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_CLEAR_WANTED,
        |mut caller: C<'_>, kind: i32, which: i64, of: i64| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Wanted {
                    of: owner(kind, which)?,
                    faction: faction(of),
                    bounty: None,
                };
                asks(caller, request)
            })
        },
    )?;
    Ok(())
}

/// Safe zones, the protection of the story, and disguises.
fn protection(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_SET_SAFE_ZONE,
        |mut caller: C<'_>, at: i32, metres: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::SafeZone {
                    at: SimId(at as u32),
                    metres: u32::try_from(metres).map_err(|_| SIM_ERR_INVALID_CMD)?,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_SET_PROTECTED,
        |mut caller: C<'_>, who: i32, on: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Protect {
                    who: SimId(who as u32),
                    on: on != 0,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_SET_DISGUISE,
        |mut caller: C<'_>, who: i32, of: i64| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Disguise {
                    who: SimId(who as u32),
                    faction: Some(faction(of)),
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_CLEAR_DISGUISE,
        |mut caller: C<'_>, who: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Disguise {
                    who: SimId(who as u32),
                    faction: None,
                };
                asks(caller, request)
            })
        },
    )?;
    Ok(())
}

fn made(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_SET_GROUP,
        |mut caller: C<'_>, who: i32, group: i32| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Group {
                    who: SimId(who as u32),
                    group: group as u32,
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_CREATE_FACTION,
        |mut caller: C<'_>, id: i32, id_len: i32, title: i32, title_len: i32, like: i64| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Create {
                    id: text(caller, id, id_len, MOST_FACTION_NAME_BYTES)?,
                    title: text(caller, title, title_len, MOST_FACTION_NAME_BYTES)?,
                    like: faction(like),
                };
                asks(caller, request)
            })
        },
    )?;
    linker.func_wrap(
        FACTION_MODULE,
        IMPORT_REMOVE_FACTION,
        |mut caller: C<'_>, of: i64| {
            answer(&mut caller, FUEL_REQUEST, |caller| {
                let request = FactionRequest::Remove {
                    faction: faction(of),
                };
                asks(caller, request)
            })
        },
    )?;
    Ok(())
}
