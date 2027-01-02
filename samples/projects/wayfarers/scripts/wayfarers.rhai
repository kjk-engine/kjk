// What the players earn, and the ship that each of them has. This script is the same in all three
// kinds of games. It always names the character who has earned something, and the rules of the
// session say whose purse that is.

// The places to find, and what finding them is worth.
const PLACES = [
    #{ place: "wayfarers:poi/silent_freighter", credits: 300 },
    #{ place: "wayfarers:poi/raider_camp", credits: 500 },
    #{ place: "wayfarers:poi/drifting_cargo", credits: 200 },
];
// The faction of the raiders, and what one of their ships is worth.
const RAIDERS = 1;
const FOR_RAIDER = 250;
// What a party that goes aboard a wreck finds there.
const FOR_WRECK = 600;
const FIRST_SHIP = "wayfarers:loadout/first_ship";
// Where the ship comes down, in metres to the front and to the left of the character. The first
// place that is free counts.
const BESIDE = [
    #{ x: 16, y: 0, words: "16 metres in front of you" },
    #{ x: 0, y: 20, words: "20 metres to your left" },
    #{ x: 0, y: -20, words: "20 metres to your right" },
    #{ x: -20, y: 0, words: "20 metres behind you" },
    #{ x: 35, y: 0, words: "35 metres in front of you" },
];

fn on_event(ctx) {
    switch ctx.topic {
        "space.travel.ended" => finds(ctx.actors[0]),
        "vehicle.disabled" => falls(ctx.actors[0], ctx.actors[1]),
        "space.dock.granted" => boards(ctx.actors[0], ctx.actors[1]),
        "screen.opened" => tells_of_ship(ctx.actors[0]),
        "screen.pressed" => { if ctx.data.control == "BTN_CALL" { calls_ship(ctx.actors[0]); } },
        "vehicle.created" => gets_ship(ctx),
        "change.refused" => { if ctx.data["request"] == "create" { gets_no_ship(ctx); } },
    }
}

// The ship of the character, or `()` when there is none in the areas that run now.
fn ship_of(who) {
    let own = table_get("ships", permanent_id(who));
    if own == () { return (); }
    let ship = entity_of(parse_int(own));
    if ship == () || read_craft(ship) == () { return (); }
    ship
}

fn tells_of_ship(who) {
    let text = "You have no ship here.";
    let ship = ship_of(who);
    if ship != () {
        let own = read_craft(ship);
        text = `Your ship is here. Its hull has ${own.hull} of ${own.hull_most} points.`;
    } else if table_get("ships", permanent_id(who)) != () {
        text = "Your ship is somewhere else.";
    }
    set_screen_value(who, "ship", text);
}

// Each character gets one ship. It comes down beside the character. The table changes at once, so a
// second press in the same moment brings no second ship. The number of the ship comes later.
fn calls_ship(who) {
    let own = permanent_id(who);
    if table_get("ships", own) != () { return; }
    table_set("ships", own, "0");
    comes_down(who, 0);
}

// The ship tries the place with this number in the list BESIDE.
fn comes_down(who, number) {
    table_set("calls", permanent_id(who), "" + number);
    let place = BESIDE[number];
    create_craft(#{ vehicle: FIRST_SHIP, near: who, x: place.x, y: place.y, z: 3, key: who });
}

// The new ship belongs to the character whose number is the key.
fn gets_ship(ctx) {
    if ctx.data["mod"] != "wayfarers" { return; }
    let who = parse_int(ctx.data["key"]);
    let own = permanent_id(who);
    table_set("ships", own, "" + permanent_id(ctx.actors[0]));
    let place = BESIDE[parse_int(table_get("calls", own))];
    table_remove("calls", own);
    set_screen_value(who, "ship", `Your ship has come. It is ${place.words}.`);
}

// Something is in the way of the ship, so it tries the next place. When no place is free, the
// character can call it again somewhere else.
fn gets_no_ship(ctx) {
    let who = parse_int(ctx.data["key"]);
    let own = permanent_id(who);
    let next = parse_int(table_get("calls", own)) + 1;
    if ctx.data["reason"] == "room" && next < BESIDE.len() {
        comes_down(who, next);
        return;
    }
    table_remove("calls", own);
    table_remove("ships", own);
    set_screen_value(who, "ship", "Your ship cannot come down here. Try it where more space is free.");
}

// The character of a player who steers the ship, or `()`.
fn pilot_of(ship) {
    if ship == () { return (); }
    let own = read_craft(ship);
    if own == () || !own.is_party { return (); }
    own.pilot
}

fn pays(who, credits, why) {
    request_trade(credits, who, [#{ to: who, credits: credits }]);
    emit_event("wayfarers.earned", `why=${why}` + "\n" + `credits=${credits}`, who, ());
}

// Each place counts once in a world, for the character who gets there first.
fn finds(ship) {
    let who = pilot_of(ship);
    if who == () { return; }
    let near = read_ship(ship).near;
    for number in 0..PLACES.len() {
        let place = PLACES[number];
        let key = "found." + number;
        if place.place == near && kv_get(key) == () {
            kv_set(key, 1);
            pays(who, place.credits, "found");
        }
    }
}

fn falls(ship, by) {
    let who = pilot_of(by);
    let wreck = read_craft(ship);
    if who == () || wreck == () || wreck.is_object || wreck.faction != RAIDERS { return; }
    pays(who, FOR_RAIDER, "raider");
}

// A ship of a player docked at a ship that is out of action.
fn boards(ship, other) {
    let who = pilot_of(ship);
    if who == () || other == () { return; }
    let wreck = read_craft(other);
    if wreck == () || !wreck.is_out { return; }
    // The permanent number of the wreck is never used again, so nobody finds something twice.
    let number = permanent_id(other);
    if table_get("wrecks", number) != () { return; }
    table_set("wrecks", number, "1");
    pays(who, FOR_WRECK, "wreck");
}
