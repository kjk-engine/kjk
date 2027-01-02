//! The handling model `twin_engine` of the podracer.
//!
//! `kjk_handling` runs once in each tick for each racer. It gets what the pilot wants, how the
//! racer moves and the numbers of its record. It gives how the racer speeds up and turns. kjk
//! moves the racer and stops it at walls.
//!
//! All directions are along the axes of the racer: forward, left and up.

#![no_std]

mod engines;
mod math;

use engines::{Engines, Order};
use math::{Vec3, across, add, clamp, cross, dot, scale, unit};
use mod_abi::vehicle::{HandlingOut, handling, vehicle, vehicle_buttons};

mod_abi::export_io_buffer!();

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    core::arch::wasm32::unreachable()
}

/// The host calls it once when it loads the module. This module has nothing to prepare.
#[unsafe(no_mangle)]
pub extern "C" fn init_post_load() {}

/// Where the rays to the ground start, in metres from the middle.
const CORNERS: [[f32; 2]; 4] = [[4.0, 1.7], [4.0, -1.7], [-4.0, 1.0], [-4.0, -1.0]];
/// How far below its height the racer still feels the ground, as a multiple of the height.
const REACH: f32 = 2.5;
/// How far ahead the racer looks for a hill, in seconds of its way.
const LOOKS_AHEAD_S: f32 = 0.2;
/// The spring that holds the racer at its height, as the square of its frequency and its damping.
const SPRING: f32 = 250.0;
const DAMPING: f32 = 25.0;
/// The strongest push of the spring, in metres per second squared.
const MOST_LIFT: f32 = 120.0;
/// How much slower the racer gets each second without power, in metres per second.
const COAST: f32 = 9.0;
/// The speed backwards, in metres per second.
const REVERSE: f32 = 6.0;
/// How much more push the boost gives.
const BOOST: f32 = 1.5;
/// How much of the push and of the grip is left in the air.
const IN_AIR: f32 = 0.25;
/// How quickly the racer leans to where it should, and how quickly it begins to turn, both as
/// shares of the way in a second.
const LEAN_HZ: f32 = 6.0;
const TURN_HZ: f32 = 10.0;
const RADIANS: f32 = core::f32::consts::PI / 180.0;

/// The ground below the racer.
struct Ground {
    /// How far the middle is above it, in metres.
    above: f32,
    normal: Vec3,
}

/// How far `place` is above the ground, and the direction away from the ground. `up` points
/// against the gravity.
fn below(place: Vec3, up: Vec3, height: f32) -> Option<(f32, Vec3)> {
    // A ray starts above the racer, because a step of the ground can be higher than its belly.
    let long = height * (1.0 + REACH);
    let from = add(place, scale(up, height));
    let met = vehicle::cast(from, add(from, scale(up, -long)), 0.0)?;
    (met.fraction > 0.0).then(|| (met.fraction * long - height, met.normal))
}

fn ground(up: Vec3, height: f32, vel: Vec3) -> Option<Ground> {
    let (mut found, mut above, mut normals) = (0.0, 0.0, [0.0; 3]);
    for [x, y] in CORNERS {
        if let Some((far, normal)) = below([x, y, 0.0], up, height) {
            found += 1.0;
            above += far;
            normals = add(normals, normal);
        }
    }
    if found == 0.0 {
        return None;
    }
    let normal = unit(normals).filter(|normal| dot(*normal, up) > 0.3);
    let normal = normal.unwrap_or(up);
    let mut above = above / found;
    // A hill ahead lifts the racer before it gets there.
    let ahead = scale(across(vel, normal), LOOKS_AHEAD_S);
    if let Some((far, _)) = below(ahead, up, height)
        && far < above
    {
        above = far;
    }
    Some(Ground { above, normal })
}

/// # Safety
/// The host calls it with its input and with room for the output.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn kjk_handling(input: *const u8, _: u32, output: *mut u8, _: u32) -> i32 {
    // SAFETY: these are the arguments of the host.
    let handling = unsafe { handling(input, output) };
    let (ctx, dt) = (handling.ctx, handling.seconds());
    // The order of the keys in `mod.toml`. What parts and damage change comes in `ctx`.
    let &[
        height,
        _,
        _,
        _,
        _,
        _,
        spool_s,
        grip_hz,
        heat_s,
        cool_s,
        bank_deg,
    ] = handling.numbers
    else {
        return 1;
    };
    let steer = ctx.rotate[1];
    let throttle = ctx.translate[0];
    let is_boosting =
        handling.is_pressed(vehicle_buttons::BOOST) && ctx.boost_speed > 0.0 && throttle > 0.0;
    let mut engines = Engines::read(&ctx.state);
    let order = Order {
        throttle: clamp(throttle, 0.0, 1.0),
        steer,
        is_boosting,
        spool_s,
        heat_s,
        cool_s,
    };
    engines.run(&order, dt);
    let turn = engines.turn(steer);

    let up = unit(scale(ctx.gravity, -1.0)).unwrap_or([0.0, 0.0, 1.0]);
    let ground = ground(up, height, ctx.vel);
    let hold = if ground.is_some() { 1.0 } else { IN_AIR };
    let normal = ground.as_ref().map_or(up, |ground| ground.normal);
    let ahead = unit(across([1.0, 0.0, 0.0], normal)).unwrap_or([1.0, 0.0, 0.0]);
    let left = cross(normal, ahead);

    // Forward and back.
    let speed = dot(ctx.vel, ahead);
    let is_braking = handling.is_pressed(vehicle_buttons::BRAKE);
    let top = if is_boosting {
        ctx.boost_speed
    } else {
        ctx.top_speed
    };
    let aim = if is_braking {
        0.0
    } else if throttle < 0.0 {
        throttle * REVERSE
    } else {
        engines.power() * top
    };
    let slower = if is_braking || throttle < 0.0 {
        ctx.thrust[1]
    } else {
        COAST
    };
    let faster = ctx.thrust[0] * if is_boosting { BOOST } else { 1.0 };
    let push = clamp((aim - speed) / dt, -slower, faster) * hold;
    // The racer slides to the outer side of a turn until its grip has caught up.
    let grip = -dot(ctx.vel, left) * clamp(grip_hz * hold, 0.0, 1.0 / dt);
    let mut accel = add(scale(ahead, push), scale(left, grip));
    if let Some(ground) = &ground {
        // The racer hangs on its spring, which carries its weight. It cannot pull the racer
        // down harder than the gravity does.
        let fall = -dot(ctx.gravity, up);
        let lift = SPRING * (height - ground.above) - DAMPING * dot(ctx.vel, normal);
        accel = add(accel, scale(ctx.gravity, -1.0));
        accel = add(accel, scale(normal, clamp(lift, -fall, MOST_LIFT)));
    }

    // It stands the way the ground does, and it leans into a turn.
    let bank = bank_deg * RADIANS * turn;
    let top = unit(add(normal, scale(left, bank))).unwrap_or(normal);
    let lean = cross([0.0, 0.0, 1.0], top);
    let wanted = [lean[0] * LEAN_HZ, lean[1] * LEAN_HZ, turn * ctx.turn[1]];
    let quick = clamp(TURN_HZ, 0.0, 1.0 / dt);
    let spin_accel = [0, 1, 2].map(|axis| (wanted[axis] - ctx.spin[axis]) * quick);

    handling.answer(HandlingOut {
        accel,
        is_grounded: u32::from(ground.is_some()),
        spin_accel,
        state: engines.write(),
        ..HandlingOut::default()
    })
}
