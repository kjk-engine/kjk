//! The hooks and the functions of `kjk.vehicle@1` (`mod_abi::vehicle`).

use std::sync::{Arc, Mutex, PoisonError};

use mod_abi::NO_ID;
use mod_abi::campaign::{FUEL_REQUEST, FUEL_ROW};
use mod_abi::vehicle::{
    self as abi, CRAFT_DAMAGE_FUEL, Cast, CraftDamageCtx, CraftHarm as Harm, FUEL_CAST,
    FUEL_CONTACT, FUEL_CRAFT, HANDLING_FUEL, HandlingCtx, HandlingOut, IMPORT_CAST,
    IMPORT_CHANGE_CRAFT_HULL, IMPORT_CHANGE_CRAFT_STAT, IMPORT_CREATE_CRAFT, IMPORT_DOCK_CRAFT,
    IMPORT_LIST_CRAFTS, IMPORT_LOCK_CRAFT_SEAT, IMPORT_ORDER_CRAFT, IMPORT_READ_CRAFT,
    IMPORT_READ_CRAFT_CARGO, IMPORT_READ_CRAFT_CONTACTS, IMPORT_READ_CRAFT_PARTS,
    IMPORT_READ_CRAFT_SEATS, IMPORT_REFIT_CRAFT_PART, IMPORT_REMOVE_CRAFT, IMPORT_SEAT_CHARACTER,
    IMPORT_SET_CRAFT_CARGO, IMPORT_SET_CRAFT_GUNNER, IMPORT_SET_CRAFT_PART, IMPORT_SET_CRAFT_PILOT,
    IMPORT_SET_CREW_SKILL, IMPORT_SWITCH_CRAFT_PART, IMPORT_UNDOCK_CRAFT, IMPORT_UNSEAT_CHARACTER,
    NO_PART, PART_FUEL, PartRow, PartsCtx, VEHICLE_MODULE,
};
use mod_abi::wasm::{
    SIM_ERR_INVALID_CMD, SIM_ERR_INVALID_PTR, SIM_ERR_NOT_FOUND, SIM_ERR_UNAVAILABLE,
};
use sim_core::campaign::Request;
use sim_core::cold_cx::ColdCx;
use sim_core::costs::Meter;
use sim_core::craft::{
    Camp, CraftDamageHook, CraftHarm, CraftRequest, Crafts, NewCraft, PartHook, PilotOrder, Stat,
};
use sim_core::{InternId, SimId};
use wasmparser::ValType;
use wasmtime::{Linker, Store};

use crate::adapters::GuestHandle;
use crate::campaign::{answer_rows, ask};
use crate::cold::{C, answer, read, with_cx, write};
use crate::fault::ModFault;
use crate::flat::{Put, Take};
use crate::guest::{Compiled, Limits};
use crate::validate::hook;

const I: ValType = ValType::I32;
/// The number of a name.
const L: ValType = ValType::I64;
const F: ValType = ValType::F32;

/// Every function of this file with its parameters. All of them give an `i32`.
pub(crate) const IMPORTS: [(&str, &str, &[ValType]); 24] = [
    (VEHICLE_MODULE, IMPORT_CAST, &[I, I, F, I]),
    (VEHICLE_MODULE, IMPORT_LIST_CRAFTS, &[I; 3]),
    (VEHICLE_MODULE, IMPORT_READ_CRAFT, &[I; 2]),
    (VEHICLE_MODULE, IMPORT_READ_CRAFT_CARGO, &[I]),
    (VEHICLE_MODULE, IMPORT_READ_CRAFT_PARTS, &[I; 4]),
    (VEHICLE_MODULE, IMPORT_READ_CRAFT_SEATS, &[I; 4]),
    (VEHICLE_MODULE, IMPORT_READ_CRAFT_CONTACTS, &[I; 4]),
    (VEHICLE_MODULE, IMPORT_CHANGE_CRAFT_STAT, &[I; 5]),
    (VEHICLE_MODULE, IMPORT_CHANGE_CRAFT_HULL, &[I; 2]),
    (VEHICLE_MODULE, IMPORT_SET_CRAFT_PART, &[I, L, I]),
    (VEHICLE_MODULE, IMPORT_SWITCH_CRAFT_PART, &[I, L, I]),
    (VEHICLE_MODULE, IMPORT_REFIT_CRAFT_PART, &[I, L, L]),
    (VEHICLE_MODULE, IMPORT_SET_CRAFT_PILOT, &[I, L, I]),
    (VEHICLE_MODULE, IMPORT_ORDER_CRAFT, &[I, I, I, F, F, F]),
    (VEHICLE_MODULE, IMPORT_CREATE_CRAFT, &[I]),
    (VEHICLE_MODULE, IMPORT_REMOVE_CRAFT, &[I]),
    (VEHICLE_MODULE, IMPORT_SEAT_CHARACTER, &[I, I, L]),
    (VEHICLE_MODULE, IMPORT_UNSEAT_CHARACTER, &[I]),
    (VEHICLE_MODULE, IMPORT_SET_CREW_SKILL, &[I, L, I]),
    (VEHICLE_MODULE, IMPORT_SET_CRAFT_GUNNER, &[I, L, L]),
    (VEHICLE_MODULE, IMPORT_LOCK_CRAFT_SEAT, &[I, L, I]),
    (VEHICLE_MODULE, IMPORT_SET_CRAFT_CARGO, &[I; 2]),
    (VEHICLE_MODULE, IMPORT_DOCK_CRAFT, &[I]),
    (VEHICLE_MODULE, IMPORT_UNDOCK_CRAFT, &[I]),
];

/// What is around a vehicle, for the handling model of a mod.
pub trait Around {
    /// What a sphere of `radius` metres meets first on its way from `from` to `to`. A radius of
    /// 0 stands for a ray. All of it is along the axes of the vehicle and from its middle.
    fn cast(&self, from: [f32; 3], to: [f32; 3], radius: f32) -> Option<Cast>;
}

/// What is around the vehicle of the running call. It is in the store's data only while the call
/// runs.
pub(crate) struct AroundCall(*const (dyn Around + 'static));

// SAFETY: `AroundGuard` puts an `AroundCall` into the store right before a call and takes it out
// again before the call returns or unwinds, so the pointer never outlives the call and never
// leaves its thread.
unsafe impl Send for AroundCall {}

/// Takes the surroundings out of the store again when it is dropped.
pub(crate) struct AroundGuard<'a>(pub(crate) &'a mut Store<Limits>);

impl<'a> AroundGuard<'a> {
    /// # Safety
    /// The guard must be dropped before `around` ends.
    pub(crate) unsafe fn enter(
        store: &'a mut Store<Limits>,
        around: Option<&(dyn Around + '_)>,
    ) -> Self {
        store.data_mut().around = around.map(|around| {
            let around: *const (dyn Around + '_) = around;
            // SAFETY: only the lifetime changes, and the caller keeps the guard shorter than it.
            AroundCall(unsafe {
                std::mem::transmute::<*const (dyn Around + '_), *const (dyn Around + 'static)>(
                    around,
                )
            })
        });
        Self(store)
    }
}

impl Drop for AroundGuard<'_> {
    fn drop(&mut self) {
        self.0.data_mut().around = None;
    }
}

/// Gives the functions to every module that imports them.
pub(crate) fn register(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_CAST,
        |mut caller: C<'_>, from: i32, to: i32, radius: f32, out: i32| {
            answer(&mut caller, FUEL_CAST, |caller| {
                let mut place = |at: i32| -> Result<[f32; 3], i32> {
                    let bytes = read(caller, at, 12, 12)?;
                    Ok(<[f32; 3]>::take(&bytes))
                };
                let (from, to) = (place(from)?, place(to)?);
                let is_good = |place: [f32; 3]| place.iter().all(|part| part.is_finite());
                if !is_good(from) || !is_good(to) || !(0.0..=MOST_RADIUS_M).contains(&radius) {
                    return Err(SIM_ERR_INVALID_PTR);
                }
                let around = caller.data().around.as_ref().ok_or(SIM_ERR_UNAVAILABLE)?;
                // SAFETY: an `AroundCall` is in the store only while its guard lives.
                let found = unsafe { &*around.0 }.cast(from, to, radius);
                let Some(found) = found else { return Ok(0) };
                let mut bytes = [0; size_of::<Cast>()];
                found.put(&mut bytes);
                write(caller, out, bytes.len() as i32, &bytes)?;
                Ok(1)
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_LIST_CRAFTS,
        |mut caller: C<'_>, after: i32, out: i32, cap: i32| {
            answer_rows(&mut caller, |caller| {
                let most = usize::try_from(cap).map_err(|_| SIM_ERR_INVALID_PTR)?;
                let ids = crafts(caller, |crafts| Ok(crafts.list(after as u32, most)))?;
                let bytes: Vec<u8> = ids.iter().flat_map(|id| id.0.to_le_bytes()).collect();
                write(caller, out, bytes.len() as i32, &bytes)?;
                Ok((ids.len() as i32, ids.len()))
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_READ_CRAFT,
        |mut caller: C<'_>, craft: i32, out: i32| {
            answer(&mut caller, FUEL_CRAFT, |caller| {
                let facts = crafts(caller, |crafts| {
                    crafts.craft(SimId(craft as u32)).ok_or(SIM_ERR_NOT_FOUND)
                })?;
                write_one(caller, out, &facts)
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_READ_CRAFT_CARGO,
        |mut caller: C<'_>, craft: i32| {
            answer(&mut caller, FUEL_ROW, |caller| {
                let kg = crafts(caller, |crafts| {
                    crafts.cargo(id(craft)).ok_or(SIM_ERR_NOT_FOUND)
                })?;
                Ok(i32::try_from(kg).unwrap_or(i32::MAX))
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_READ_CRAFT_PARTS,
        |mut caller: C<'_>, craft: i32, first: i32, out: i32, cap: i32| {
            answer_rows(&mut caller, |caller| {
                read_rows(caller, (out, first, cap), |crafts| crafts.parts(id(craft)))
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_READ_CRAFT_SEATS,
        |mut caller: C<'_>, craft: i32, first: i32, out: i32, cap: i32| {
            answer_rows(&mut caller, |caller| {
                read_rows(caller, (out, first, cap), |crafts| crafts.seats(id(craft)))
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_READ_CRAFT_CONTACTS,
        |mut caller: C<'_>, craft: i32, first: i32, out: i32, cap: i32| {
            answer_rows(&mut caller, |caller| {
                let (count, contacts) = read_rows(caller, (out, first, cap), |crafts| {
                    crafts.contacts(id(craft))
                })?;
                // A contact costs as much as this many rows.
                Ok((count, contacts * (FUEL_CONTACT / FUEL_ROW) as usize))
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_CHANGE_CRAFT_STAT,
        |mut caller: C<'_>, craft: i32, key: i32, stat: i32, by: i32, for_ms: i32| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::Tune {
                    craft: id(craft),
                    key: key as u32,
                    stat: Stat::of(stat as u32).ok_or(SIM_ERR_INVALID_CMD)?,
                    by,
                    for_ms: for_ms as u32,
                })
            })
        },
    )?;
    register_systems(linker)?;
    register_crews(linker)
}

/// Writes `facts` into the memory of a guest.
pub(crate) fn write_one(caller: &mut C<'_>, out: i32, facts: &impl Put) -> Result<i32, i32> {
    let mut bytes = vec![0; facts.size()];
    facts.put(&mut bytes);
    write(caller, out, bytes.len() as i32, &bytes)?;
    Ok(0)
}

fn id(number: i32) -> SimId {
    SimId(number as u32)
}

fn name(number: i64) -> InternId {
    InternId(number as u64)
}

/// The answer to a guest that asks for the change that `request` makes of its arguments.
pub(crate) fn asks(
    caller: &mut C<'_>,
    request: impl FnOnce(&mut C<'_>) -> Result<CraftRequest, i32>,
) -> wasmtime::Result<i32> {
    answer(caller, FUEL_REQUEST, |caller| {
        let request = request(caller)?;
        request.check().map_err(|_| SIM_ERR_INVALID_CMD)?;
        ask(caller, Request::Craft(request))
    })
}

/// The functions that change the hull and the parts of a vehicle.
fn register_systems(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_CHANGE_CRAFT_HULL,
        |mut caller: C<'_>, craft: i32, points: i32| {
            let craft = id(craft);
            asks(&mut caller, |_| Ok(CraftRequest::Hull { craft, points }))
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_SET_CRAFT_PART,
        |mut caller: C<'_>, craft: i32, hardpoint: i64, integrity: i32| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::Part {
                    craft: id(craft),
                    hardpoint: name(hardpoint),
                    integrity: integrity as u32,
                })
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_SWITCH_CRAFT_PART,
        |mut caller: C<'_>, craft: i32, hardpoint: i64, is_on: i32| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::Switch {
                    craft: id(craft),
                    hardpoint: name(hardpoint),
                    is_on: is_on != 0,
                })
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_REFIT_CRAFT_PART,
        |mut caller: C<'_>, craft: i32, hardpoint: i64, part: i64| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::Refit {
                    craft: id(craft),
                    hardpoint: name(hardpoint),
                    part: name(part),
                })
            })
        },
    )?;
    Ok(())
}

/// The functions that create vehicles and that move them and their crews.
fn register_crews(linker: &mut Linker<Limits>) -> wasmtime::Result<()> {
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_SET_CRAFT_PILOT,
        |mut caller: C<'_>, craft: i32, pilot: i64, faction: i32| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::Pilot {
                    craft: id(craft),
                    pilot: name(pilot),
                    camp: Camp::of(faction as u32).ok_or(SIM_ERR_INVALID_CMD)?,
                })
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_ORDER_CRAFT,
        |mut caller: C<'_>, craft: i32, order: i32, target: i32, x: f32, y: f32, z: f32| {
            asks(&mut caller, |_| {
                let target = (target as u32 != NO_ID).then_some(id(target));
                let at = [x, y, z];
                let at = at.iter().all(|part| part.is_finite()).then_some(at);
                let order = PilotOrder::of(order as u32, target, at);
                Ok(CraftRequest::Order {
                    craft: id(craft),
                    order: order.map_err(|_| SIM_ERR_INVALID_CMD)?,
                })
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_CREATE_CRAFT,
        |mut caller: C<'_>, new: i32| {
            asks(&mut caller, |caller| {
                let size = size_of::<abi::NewCraft>();
                let new = abi::NewCraft::take(&read(caller, new, size as i32, size)?);
                let camp = Camp::of(new.faction).ok_or(SIM_ERR_INVALID_CMD)?;
                let (turn, at_cm) =
                    NewCraft::whole(new.turn_deg, new.at).ok_or(SIM_ERR_INVALID_CMD)?;
                Ok(CraftRequest::Create(NewCraft {
                    vehicle: InternId(new.vehicle),
                    pilot: (new.pilot != 0).then_some((InternId(new.pilot), camp)),
                    near: SimId(new.near),
                    key: new.key,
                    turn,
                    at_cm,
                    exact: None,
                }))
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_REMOVE_CRAFT,
        |mut caller: C<'_>, craft: i32| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::Remove { craft: id(craft) })
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_SEAT_CHARACTER,
        |mut caller: C<'_>, who: i32, craft: i32, seat: i64| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::Seat {
                    craft: id(craft),
                    who: id(who),
                    seat: name(seat),
                })
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_UNSEAT_CHARACTER,
        |mut caller: C<'_>, who: i32| {
            asks(&mut caller, |_| Ok(CraftRequest::Unseat { who: id(who) }))
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_SET_CREW_SKILL,
        |mut caller: C<'_>, craft: i32, seat: i64, skill: i32| {
            asks(&mut caller, |_| {
                CraftRequest::crew_skill(id(craft), name(seat), i64::from(skill))
                    .map_err(|_| SIM_ERR_INVALID_CMD)
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_SET_CRAFT_GUNNER,
        |mut caller: C<'_>, craft: i32, seat: i64, gunner: i64| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::Gunner {
                    craft: id(craft),
                    seat: name(seat),
                    gunner: name(gunner),
                })
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_LOCK_CRAFT_SEAT,
        |mut caller: C<'_>, craft: i32, seat: i64, is_locked: i32| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::SeatLock {
                    craft: id(craft),
                    seat: name(seat),
                    shut: is_locked != 0,
                })
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_SET_CRAFT_CARGO,
        |mut caller: C<'_>, craft: i32, kg: i32| {
            asks(&mut caller, |_| {
                CraftRequest::cargo(id(craft), i64::from(kg)).map_err(|_| SIM_ERR_INVALID_CMD)
            })
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_DOCK_CRAFT,
        |mut caller: C<'_>, craft: i32| {
            asks(&mut caller, |_| Ok(CraftRequest::Dock { craft: id(craft) }))
        },
    )?;
    linker.func_wrap(
        VEHICLE_MODULE,
        IMPORT_UNDOCK_CRAFT,
        |mut caller: C<'_>, craft: i32| {
            asks(&mut caller, |_| {
                Ok(CraftRequest::Undock { craft: id(craft) })
            })
        },
    )?;
    Ok(())
}

/// What the running hook can read of the vehicles.
pub(crate) fn crafts<R>(
    caller: &mut C<'_>,
    f: impl FnOnce(&dyn Crafts) -> Result<R, i32>,
) -> Result<R, i32> {
    with_cx(caller, |cx| {
        let campaign = cx.campaign().map_err(|_| SIM_ERR_UNAVAILABLE)?;
        f(campaign.crafts().ok_or(SIM_ERR_UNAVAILABLE)?)
    })
    .ok_or(SIM_ERR_UNAVAILABLE)?
}

/// Writes the rows of `read` that a guest wants: from the row `first` on, and as many as fit into
/// the `cap` places at `out`. Gives how many it wrote, and how many rows there are, because
/// `answer_rows` lets the guest pay for all of them.
fn read_rows<T: Put>(
    caller: &mut C<'_>,
    (out, first, cap): (i32, i32, i32),
    read: impl FnOnce(&dyn Crafts) -> &[T],
) -> Result<(i32, usize), i32> {
    let cap = usize::try_from(cap).map_err(|_| SIM_ERR_INVALID_PTR)?;
    let first = first as u32 as usize;
    let (bytes, count, all) = crafts(caller, |crafts| {
        let all = read(crafts);
        let rows = all.get(first..).unwrap_or(&[]);
        let rows = &rows[..rows.len().min(cap)];
        let size = rows.first().map_or(0, Put::size);
        let mut bytes = vec![0; size * rows.len()];
        for (row, place) in rows.iter().zip(bytes.chunks_exact_mut(size.max(1))) {
            row.put(place);
        }
        Ok((bytes, rows.len(), all.len()))
    })?;
    write(caller, out, bytes.len() as i32, &bytes)?;
    Ok((count as i32, all))
}

/// The largest radius of a sphere of `cast`, in metres.
const MOST_RADIUS_M: f32 = 100.0;

/// Guests of one module for hooks that run in several cells and on several threads at once, such
/// as `kjk_handling`. A guest keeps nothing between two calls, so it does not matter which one
/// answers.
pub struct GuestPool {
    compiled: Arc<Compiled>,
    meter: Arc<Meter>,
    free: Mutex<Vec<GuestHandle>>,
}

impl GuestPool {
    /// The guests of `compiled`, whose calls `meter` counts. The first guest starts at once, so a
    /// module that does not start is refused here.
    pub fn new(compiled: Arc<Compiled>, meter: Arc<Meter>) -> Result<Self, ModFault> {
        let first = GuestHandle::metered(compiled.guest()?, Arc::clone(&meter));
        Ok(Self {
            compiled,
            meter,
            free: Mutex::new(vec![first]),
        })
    }

    pub fn meter(&self) -> &Arc<Meter> {
        &self.meter
    }

    /// Runs `f` with a guest that nobody else uses meanwhile.
    pub(crate) fn with<R>(&self, f: impl FnOnce(&GuestHandle) -> R) -> Option<R> {
        let free = || self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let guest = free().pop();
        let guest = match guest {
            Some(guest) => guest,
            None => {
                let guest = self
                    .compiled
                    .guest()
                    .inspect_err(|fault| eprintln!("{fault}"));
                GuestHandle::metered(guest.ok()?, Arc::clone(&self.meter))
            }
        };
        let out = f(&guest);
        free().push(guest);
        Some(out)
    }

    /// Calls `kjk_handling`. `None` when the call fails. The fault is reported then.
    pub fn handling(
        &self,
        ctx: &HandlingCtx,
        numbers: &[f32],
        around: &dyn Around,
    ) -> Option<HandlingOut> {
        let input = (*ctx, numbers);
        self.with(|handle| {
            let result = handle.with(|guest| {
                guest.call_around(
                    hook::HANDLING,
                    (HANDLING_FUEL, Some(around)),
                    input.size(),
                    size_of::<HandlingOut>(),
                    |into, _| input.put(&mut into[..]),
                    |out| Ok(HandlingOut::take(out)),
                )
            });
            result.map_err(|fault| handle.report(fault)).ok()
        })
        .flatten()
    }
}

/// `kjk_on_craft_damage`.
pub struct WasmCraftDamage {
    handle: GuestHandle,
    mod_index: u32,
}

impl WasmCraftDamage {
    pub fn new(handle: GuestHandle, mod_index: u32) -> Self {
        Self { handle, mod_index }
    }
}

impl CraftDamageHook for WasmCraftDamage {
    fn on_damage(&self, harm: &mut CraftHarm, cx: &mut ColdCx<'_>) -> Result<(), String> {
        let moment = cx.moment();
        let ctx = CraftDamageCtx {
            now_ms: moment.now_ms,
            tick: moment.tick,
            vehicle: harm.vehicle.0,
            weapon: harm.weapon.0,
            damage_type: harm.damage_type.0,
            craft: harm.craft.0,
            attacker: harm.attacker.0,
            gunner: harm.gunner.map_or(NO_ID, |gunner| gunner.0),
            side: u32::from(harm.side),
            part: harm.part.map_or(NO_PART, u32::from),
            shots: u32::from(harm.shots),
            at_cm: harm.at_cm,
            shield_left: harm.shield_left,
            hull_left: harm.hull_left,
            part_left: u32::from(harm.part_left),
            harm: Harm {
                shield: harm.shield,
                hull: harm.hull,
                part: u32::from(harm.integrity),
            },
            reserved: 0,
        };
        let sizes = (size_of::<CraftDamageCtx>(), size_of::<Harm>());
        let result = self.handle.with(|guest| {
            guest.call_cold_with(
                hook::CRAFT_DAMAGE,
                (self.mod_index, &mut *cx),
                CRAFT_DAMAGE_FUEL,
                sizes,
                |input| ctx.put(input),
                |status, output| (status == 0).then(|| Harm::take(output)),
            )
        });
        match result {
            Ok(changed) => {
                harm.shield = changed.shield;
                harm.hull = changed.hull;
                harm.integrity = u16::try_from(changed.part).unwrap_or(u16::MAX);
                Ok(())
            }
            Err(fault) => {
                let why = fault.to_string();
                self.handle.report(fault);
                Err(why)
            }
        }
    }
}

/// `kjk_part_tick`.
pub struct WasmParts {
    handle: GuestHandle,
    mod_index: u32,
}

impl WasmParts {
    pub fn new(handle: GuestHandle, mod_index: u32) -> Self {
        Self { handle, mod_index }
    }
}

impl PartHook for WasmParts {
    fn on_parts(&self, parts: &[PartRow], cx: &mut ColdCx<'_>) -> Result<(), String> {
        let moment = cx.moment();
        let head = PartsCtx {
            now_ms: moment.now_ms,
            tick: moment.tick,
            rows: parts.len() as u32,
            reserved: 0,
        };
        let sizes = (size_of::<PartsCtx>() + size_of_val(parts), 0);
        let result = self.handle.with(|guest| {
            guest.call_cold_with(
                hook::PART_TICK,
                (self.mod_index, &mut *cx),
                PART_FUEL,
                sizes,
                |input| {
                    let (first, rows) = input.split_at_mut(size_of::<PartsCtx>());
                    head.put(first);
                    for (row, into) in parts
                        .iter()
                        .zip(rows.as_chunks_mut::<{ size_of::<PartRow>() }>().0)
                    {
                        row.put(into);
                    }
                },
                |status, _| (status == 0).then_some(()),
            )
        });
        result.map_err(|fault| {
            let why = fault.to_string();
            self.handle.report(fault);
            why
        })
    }
}
