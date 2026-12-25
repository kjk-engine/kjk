//! The functions of `kjk.view_vehicle@1` (`mod_abi::view_vehicle`).

use std::sync::Arc;

use mod_abi::vehicle::PartFacts;
use mod_abi::view::{FUEL_BATCH_BASE, FUEL_SINGLE_OP};
use mod_abi::view_vehicle::{
    CraftCamera, IMPORT_LIST_VIEW_CRAFTS, IMPORT_LIST_VIEW_LANES, IMPORT_LIST_VIEW_PLACES,
    IMPORT_READ_OWN_PARTS, IMPORT_READ_OWN_SEAT, IMPORT_READ_VIEW_CRAFT, IMPORT_READ_VIEW_NAME,
    IMPORT_READ_VIEW_SPACE, IMPORT_SET_CRAFT_CAMERA, MOST_VIEW_NAME, VIEW_VEHICLE_MODULE,
    ViewCraft, ViewLane, ViewPlace, ViewSeat, ViewSpace, camera_axes,
};
use wasmparser::ValType::{self, I32, I64};
use wasmtime::{Caller, Linker};

use super::{ViewStoreData, debit_fuel, read_guest_bytes, write_guest_bytes};
use crate::flat::{Put, Take};

type C<'a> = Caller<'a, ViewStoreData>;

/// What a player knows of the vehicles around and of the star systems in one frame. The game makes
/// it only when a view module uses `kjk.view_vehicle@1`.
pub trait VehicleView: Send + Sync {
    /// The seat of the player. `None` for a character on foot.
    fn seat(&self) -> Option<ViewSeat>;
    /// The vehicles that the player knows of: the player's own first, then the nearest ones.
    fn crafts(&self) -> &[ViewCraft];
    /// The parts of the player's vehicle.
    fn parts(&self) -> &[PartFacts];
    /// Where the player is in the galaxy. `None` without star systems.
    fn space(&self) -> Option<ViewSpace>;
    /// The places in a star system, or the star systems of the galaxy for 0.
    fn places(&self, system: u64) -> Arc<[ViewPlace]>;
    /// The ways from a star system to others, or all of the galaxy for 0.
    fn lanes(&self, system: u64) -> Arc<[ViewLane]>;
    /// The name of a record in the language of the player.
    fn name(&self, number: u64) -> Option<String>;
}

/// The functions with their parameters. Each of them answers with an `i32`.
pub(super) const IMPORTS: [(&str, &[ValType]); 9] = [
    (IMPORT_READ_OWN_SEAT, &[I32]),
    (IMPORT_LIST_VIEW_CRAFTS, &[I32, I32, I32]),
    (IMPORT_READ_VIEW_CRAFT, &[I32, I32]),
    (IMPORT_READ_OWN_PARTS, &[I32, I32, I32]),
    (IMPORT_READ_VIEW_SPACE, &[I32]),
    (IMPORT_LIST_VIEW_PLACES, &[I64, I32, I32, I32]),
    (IMPORT_LIST_VIEW_LANES, &[I64, I32, I32, I32]),
    (IMPORT_READ_VIEW_NAME, &[I64, I32, I32]),
    (IMPORT_SET_CRAFT_CAMERA, &[I32]),
];

/// The answer to arguments that are wrong.
const WRONG: i32 = -1;
/// The least and the largest field of view of a camera, in degrees.
const FOV_DEG: [f32; 2] = [10.0, 130.0];

fn view(caller: &C<'_>) -> Option<Arc<dyn VehicleView>> {
    caller.data().input.as_ref()?.vehicles.clone()
}

fn bytes_of(value: &impl Put) -> Vec<u8> {
    let mut bytes = vec![0; value.size()];
    value.put(&mut bytes);
    bytes
}

/// Answers with one thing: 1, or 0 when there is none.
fn one<T: Put>(
    caller: &mut C<'_>,
    out: i32,
    of: impl FnOnce(&dyn VehicleView) -> Option<T>,
) -> wasmtime::Result<i32> {
    debit_fuel(caller, FUEL_SINGLE_OP)?;
    let Some(found) = view(caller).and_then(|view| of(&*view)) else {
        return Ok(0);
    };
    Ok(match write_guest_bytes(caller, out, &bytes_of(&found)) {
        true => 1,
        false => WRONG,
    })
}

/// Answers with the rows of a list from the place `first` on, at most `cap` of them.
fn rows<T: Put + Copy>(
    caller: &mut C<'_>,
    (first, out, cap): (i32, i32, i32),
    of: impl FnOnce(&dyn VehicleView) -> Arc<[T]>,
) -> wasmtime::Result<i32> {
    let (Ok(first), Ok(cap)) = (usize::try_from(first), usize::try_from(cap)) else {
        debit_fuel(caller, FUEL_BATCH_BASE)?;
        return Ok(WRONG);
    };
    let found = view(caller).map(|view| of(&*view));
    let found = found.as_deref().unwrap_or_default();
    let found = found.get(first..).unwrap_or_default();
    let found = &found[..found.len().min(cap)];
    let bytes = bytes_of(&found);
    debit_fuel(caller, FUEL_BATCH_BASE + bytes.len() as u64 / 4)?;
    Ok(match write_guest_bytes(caller, out, &bytes) {
        true => found.len() as i32,
        false => WRONG,
    })
}

/// A camera whose numbers can be used, with the shares held in their ranges.
fn checked(mut camera: CraftCamera) -> Option<CraftCamera> {
    let numbers = [camera.roll, camera.fov, camera.blend];
    let all = (camera.at.iter()).chain(&camera.look).chain(&numbers);
    let is_right = all.clone().all(|number| number.is_finite())
        && camera.axes <= camera_axes::MAX
        && camera.at != camera.look
        && (camera.fov == 0.0 || (FOV_DEG[0]..=FOV_DEG[1]).contains(&camera.fov));
    camera.blend = camera.blend.clamp(0.0, 1.0);
    is_right.then_some(camera)
}

pub(super) fn register(linker: &mut Linker<ViewStoreData>) -> wasmtime::Result<()> {
    let module = VIEW_VEHICLE_MODULE;
    linker.func_wrap(
        module,
        IMPORT_READ_OWN_SEAT,
        |mut caller: C<'_>, out: i32| one(&mut caller, out, |view| view.seat()),
    )?;
    linker.func_wrap(
        module,
        IMPORT_LIST_VIEW_CRAFTS,
        |mut caller: C<'_>, first: i32, out: i32, cap: i32| {
            rows(&mut caller, (first, out, cap), |view| view.crafts().into())
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_READ_VIEW_CRAFT,
        |mut caller: C<'_>, craft: i32, out: i32| {
            one(&mut caller, out, |view| {
                let own = |row: &&ViewCraft| row.craft == craft as u32;
                view.crafts().iter().find(own).copied()
            })
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_READ_OWN_PARTS,
        |mut caller: C<'_>, first: i32, out: i32, cap: i32| {
            rows(&mut caller, (first, out, cap), |view| view.parts().into())
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_READ_VIEW_SPACE,
        |mut caller: C<'_>, out: i32| one(&mut caller, out, |view| view.space()),
    )?;
    linker.func_wrap(
        module,
        IMPORT_LIST_VIEW_PLACES,
        |mut caller: C<'_>, system: i64, first: i32, out: i32, cap: i32| {
            rows(&mut caller, (first, out, cap), |view| {
                view.places(system as u64)
            })
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_LIST_VIEW_LANES,
        |mut caller: C<'_>, system: i64, first: i32, out: i32, cap: i32| {
            rows(&mut caller, (first, out, cap), |view| {
                view.lanes(system as u64)
            })
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_READ_VIEW_NAME,
        |mut caller: C<'_>, number: i64, out: i32, cap: i32| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_BATCH_BASE)?;
            let Ok(cap) = usize::try_from(cap) else {
                return Ok(WRONG);
            };
            let name = view(&caller).and_then(|view| view.name(number as u64));
            let name = name.unwrap_or_default();
            let most = name.floor_char_boundary(cap.min(MOST_VIEW_NAME));
            Ok(
                match write_guest_bytes(&mut caller, out, &name.as_bytes()[..most]) {
                    true => most as i32,
                    false => WRONG,
                },
            )
        },
    )?;
    linker.func_wrap(
        module,
        IMPORT_SET_CRAFT_CAMERA,
        |mut caller: C<'_>, at: i32| -> wasmtime::Result<i32> {
            debit_fuel(&mut caller, FUEL_SINGLE_OP)?;
            let size = size_of::<CraftCamera>();
            let camera = read_guest_bytes(&mut caller, at, size as i32, size)
                .and_then(|bytes| checked(CraftCamera::take(&bytes)));
            let Some(camera) = camera else {
                return Ok(WRONG);
            };
            if view(&caller).and_then(|view| view.seat()).is_none() {
                return Ok(0);
            }
            caller.data_mut().output.craft_camera = Some(camera);
            Ok(1)
        },
    )?;
    Ok(())
}
