// The carriers launch their fighters when somebody attacks them.

const CARRIER = "gatelanes:vehicle/carrier";
const FIGHTER = "kjk.vehicles:vehicle/courier";
const FIGHTER_PILOT = "kjk.vehicles:pilot/regular";
const FIGHTERS = 4;
// A carrier builds new fighters in 10 minutes.
const AGAIN_MS = 600000;

fn on_event(ctx) {
    switch ctx.topic {
        "vehicle.damaged" => attacked(ctx.actors[0], ctx.actors[1]),
        "vehicle.disabled" => { table_remove("launched", permanent_id(ctx.actors[0])); },
        "vehicle.created" => begins(ctx),
    }
}

// The fighters come out of the hangars on both sides of the carrier, two on each side.
fn attacked(ship, by) {
    let carrier = read_craft(ship);
    if carrier == () || carrier.vehicle != CARRIER || carrier.is_out || by == () { return; }
    let own = permanent_id(ship);
    let now = read_campaign_clock();
    let before = table_get("launched", own);
    if before != () && now - parse_int(before) < AGAIN_MS { return; }
    table_set("launched", own, "" + now);
    let camp = if carrier.is_party { "party" } else { carrier.faction };
    if camp == () { camp = "party"; }
    for number in 0..FIGHTERS {
        let side = if number % 2 == 0 { 1 } else { -1 };
        create_craft(#{
            vehicle: FIGHTER, near: ship, pilot: FIGHTER_PILOT, faction: camp,
            x: 30 - 40 * (number / 2), y: 45 * side, z: -4, turn_deg: 0, key: by,
        });
    }
    emit_event("gatelanes.launched", `fighters=${FIGHTERS}`, ship, by);
}

// A new fighter attacks the ship that attacked its carrier. The key of the fighter names that ship.
fn begins(ctx) {
    if ctx.data["mod"] != "gatelanes" { return; }
    order_craft(ctx.actors[0], "attack", parse_int(ctx.data["key"]));
}
