// What happens when a ship uses the objects of this mod, and what a ship leaves behind.

const CARGO = "salvage:object/cargo";
const MINE = "salvage:object/mine";
const ROCK = "salvage:object/rock";

// A container is worth 150 to 349 credits.
const LEAST_CREDITS = 150;
const MORE_CREDITS = 200;
// How many points a mine takes from the hull of a ship.
const MINE_DAMAGE = 400;
// The cargo of a ship that was shot down stays for 10 minutes.
const CARGO_STAYS_MS = 600000;

fn on_event(ctx) {
    switch ctx.topic {
        "space.object.interacted" => used(ctx),
        "vehicle.disabled" => loses_cargo(ctx.actors[0]),
        "vehicle.entered" => fills_space(ctx.actors[0]),
    }
}

// The ship `actors[0]` used the object `actors[1]`.
fn used(ctx) {
    let ship = ctx.actors[0];
    let object = ctx.actors[1];
    if ctx.data["object"] == CARGO {
        let who = parse_int(ctx.data["who"]);
        let credits = LEAST_CREDITS + rng_u32() % MORE_CREDITS;
        // A part of a trade without `from` creates something new.
        request_trade(object, who, [#{ to: who, credits: credits }]);
        emit_event("salvage.found", `credits=${credits}`);
    } else if ctx.data["object"] == MINE {
        change_craft_hull(ship, -MINE_DAMAGE);
        // The mine is destroyed too, and the players see the explosion.
        change_craft_hull(object, -1000);
    }
}

// A ship is out of action. Its cargo drifts on beside it.
fn loses_cargo(ship) {
    let wreck = read_craft(ship);
    if wreck == () || wreck.is_object || !wreck.in_space { return; }
    create_object(#{
        object: CARGO, near: ship, z: 12,
        vel_x: wreck.vel_x, vel_y: wreck.vel_y, vel_z: wreck.vel_z,
        turn_deg: 30, stays_ms: CARGO_STAYS_MS,
    });
}

// The space stage of the game has no star systems, so it has no wreck field. The mod puts some
// objects in front of the first ship that a player enters there.
fn fills_space(ship) {
    let own = read_craft(ship);
    if !own.in_space || !own.is_party { return; }
    if read_ship(ship) != () || kv_get("is_filled") != () { return; }
    kv_set("is_filled", 1);
    for nth in 0..3 {
        create_object(#{ object: CARGO, near: ship, x: 250 + 120 * nth, y: 50 * (nth - 1), turn_deg: 40 * nth });
    }
    for side in [-160, 160] {
        create_object(#{ object: MINE, near: ship, x: 420, y: side });
    }
    create_object(#{ object: ROCK, near: ship, x: 900, y: 260, turn_deg: 70 });
}
