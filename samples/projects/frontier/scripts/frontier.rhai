// The jobs of the stations, and the bounties for pirates.

// Each job begins at one station and ends at another one. The number of a job is its place in this
// list. A save has only this number, so new jobs belong at the end.
const JOBS = [
    #{ at: "frontier:station/haven_dock", to: "frontier:station/forge_yard", goal: "Forge Yard", what: "Medicine", kg: 2500, pay: 900 },
    #{ at: "frontier:station/haven_dock", to: "frontier:station/ember_rest", goal: "Ember Rest", what: "Water filters", kg: 4000, pay: 2600 },
    #{ at: "frontier:station/forge_yard", to: "frontier:station/haven_dock", goal: "Haven Dock", what: "Steel plates", kg: 6000, pay: 1100 },
    #{ at: "frontier:station/forge_yard", to: "frontier:station/ember_rest", goal: "Ember Rest", what: "Spare parts", kg: 1500, pay: 1300 },
    #{ at: "frontier:station/ember_rest", to: "frontier:station/haven_dock", goal: "Haven Dock", what: "Ice cores", kg: 5000, pay: 2900 },
];
// The faction of the pirates, and what a ship of them is worth.
const PIRATES = 1;
const BOUNTY = 400;
const BOUNTY_FOR_LARGE = 4000;
// A ship with more hull points than this is a large one.
const LARGE_HULL = 10000;

fn on_event(ctx) {
    switch ctx.topic {
        "screen.opened" => shows_job(ctx.actors[0]),
        "screen.page.asked" => sends_jobs(ctx.actors[0]),
        "screen.pressed" => pressed(ctx),
        "space.travel.ended" => arrives(ctx.actors[0]),
        "space.jump.exited" => arrives(ctx.actors[0]),
        "vehicle.disabled" => falls(ctx.actors[0], ctx.actors[1]),
    }
}

// The ship that the character `who` flies, or `()`.
fn ship_of(who) {
    for craft in list_crafts() {
        let own = read_craft(craft);
        if own != () && own.is_party && own.pilot == who { return craft; }
    }
    ()
}

// The station at which the ship is, or `()`.
fn station_of(ship) {
    if ship == () { return (); }
    let place = read_ship(ship);
    if place == () { return (); }
    place.near
}

// Sends the jobs of the station where the player's ship is.
fn sends_jobs(who) {
    let here = station_of(ship_of(who));
    let rows = [];
    for number in 0..JOBS.len() {
        let job = JOBS[number];
        if job.at == here {
            rows.push(#{ key: number, cells: [job.what, job.goal, job.kg, job.pay] });
        }
    }
    send_page(who, #{ table: "jobs", first: 0, total: rows.len(), rows: rows });
}

fn shows_job(who) {
    let own = kv_get("job");
    let text = "You have no job.";
    if own != () {
        let job = JOBS[own];
        text = `${job.what} for ${job.goal}: ${job.pay} credits`;
    }
    set_screen_value(who, "job", text);
}

fn pressed(ctx) {
    let who = ctx.actors[0];
    if ctx.data.control == "BTN_TAKE" {
        if "key" in ctx.data { takes(who, parse_int(ctx.data["key"])); }
    } else if ctx.data.control == "BTN_DROP" {
        gives_up(ship_of(who));
    }
    shows_job(who);
}

// The player takes a job. The host checks everything again, because a changed game can press any
// button.
fn takes(who, number) {
    if number < 0 || number >= JOBS.len() || kv_get("job") != () { return; }
    let ship = ship_of(who);
    let job = JOBS[number];
    if station_of(ship) != job.at { return; }
    kv_set("job", number);
    // A ship with cargo speeds up and brakes more slowly.
    set_craft_cargo(ship, job.kg);
    emit_event("frontier.job.taken", `job=${number}`);
}

fn gives_up(ship) {
    if kv_get("job") == () { return; }
    emit_event("frontier.job.lost", `job=${kv_get("job")}`);
    kv_remove("job");
    if ship != () { set_craft_cargo(ship, 0); }
}

// A ship has come to the end of a flight or of a jump.
fn arrives(ship) {
    let number = kv_get("job");
    if number == () { return; }
    let own = read_craft(ship);
    if own == () || !own.is_party || own.pilot == () { return; }
    let job = JOBS[number];
    if station_of(ship) != job.to { return; }
    kv_remove("job");
    set_craft_cargo(ship, 0);
    // A part of a trade without `from` creates something new.
    request_trade(number, own.pilot, [#{ to: own.pilot, credits: job.pay }]);
    emit_event("frontier.job.done", `job=${number}` + "\n" + `pay=${job.pay}`);
}

// The ship `ship` is out of action, and `by` has done it.
fn falls(ship, by) {
    let wreck = read_craft(ship);
    if wreck == () || wreck.is_object { return; }
    if wreck.is_party {
        gives_up(ship);
        return;
    }
    if by == () || wreck.faction != PIRATES { return; }
    let hunter = read_craft(by);
    if hunter == () || !hunter.is_party || hunter.pilot == () { return; }
    let bounty = if wreck.hull_most > LARGE_HULL { BOUNTY_FOR_LARGE } else { BOUNTY };
    request_trade(1000, hunter.pilot, [#{ to: hunter.pilot, credits: bounty }]);
    emit_event("frontier.bounty", `credits=${bounty}`);
}
