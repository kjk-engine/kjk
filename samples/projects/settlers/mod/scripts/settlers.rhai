// The datapad of the settlers: the first credits, the speeder that comes when it is called, an
// engine for a ship, and the tax for the town. A remote control calls the speeder too.
//
// The program of the project approves every trade, so the script gives nothing before it has heard
// `trade.accepted`.

const FIRST_CREDITS = 1000;
const TAX = 50;
const TOWN = "settlers:faction/town";
const TOWN_PURSE = "faction:settlers:faction/town";
// The fame with the town of somebody who has got the first credits.
const KNOWN = 1;
const SPEEDER = "settlers:vehicle/landspeeder";
const ENGINE = "settlers:part/tuned_engine";
const ENGINE_PRICE = 600;
const ENGINE_PLACE = "engine_left";

fn on_event(ctx) {
    let who = ctx.actors[0];
    switch ctx.topic {
        "screen.opened" => { welcomes(who); shows(who); },
        "screen.pressed" => pressed(who, ctx.data.control),
        "trade.accepted" => accepted(parse_int(ctx.data.number)),
        "trade.refused" => refused(parse_int(ctx.data.number), ctx.data.reason),
        "vehicle.created" => { if ctx.data["mod"] == "settlers" { has_come(who, parse_int(ctx.data["key"])); } },
        "change.refused" => { if ctx.data["change"] == "vehicle" { not_changed(who, ctx); } },
    }
}

fn pressed(who, control) {
    switch control {
        "BTN_CALL" => calls_speeder(who),
        "BTN_STORE" => stores_speeder(who),
        "BTN_ENGINE" => buys_engine(who),
        "BTN_TAX" => asks(who, "tax", 0, [#{ from: who, to: TOWN_PURSE, credits: TAX }]),
    }
}

// `items` in `mod.toml` names the remote control, so no other item comes here.
fn on_item_use(ctx) {
    calls_speeder(ctx.user);
}

fn say(who, text) { set_screen_value(who, "said", text); }

fn shows(who) {
    set_screen_value(who, "credits", read_purse(who, "credits"));
}

// Asks for a trade and writes down what it is for.
fn asks(who, what, ship, parts) {
    let last = kv_get("trades");
    let number = if last == () { 1 } else { last + 1 };
    kv_set("trades", number);
    table_set("orders", number, `${what} ${who} ${ship}`);
    say(who, "The trade waits for the program of the project.");
    request_trade(number, who, parts);
}

// Everybody gets some credits when they open the datapad for the first time. The table changes at
// once, so nobody gets them twice in the same moment. Each universe has a table of its own. The fame
// travels along with the character, so nobody gets the credits again in the other universe.
fn welcomes(who) {
    let own = permanent_id(who);
    if table_get("settlers", own) != () { return; }
    if faction_reputation(who, TOWN).fame >= KNOWN { return; }
    table_set("settlers", own, "1");
    add_fame(who, TOWN, KNOWN);
    asks(who, "welcome", 0, [#{ to: who, credits: FIRST_CREDITS }]);
}

fn accepted(number) {
    let order = table_get("orders", number);
    if order == () { return; }
    table_remove("orders", number);
    let parts = order.split(" ");
    let who = parse_int(parts[1]);
    if parts[0] == "engine" {
        // The one who paid gets the credits back when the ship is gone or cannot have the engine.
        table_set("fittings", parse_int(parts[2]), "" + who);
        refit_craft_part(parse_int(parts[2]), ENGINE_PLACE, ENGINE);
        say(who, "The new engine is in its place.");
    } else if parts[0] == "tax" {
        say(who, "The town thanks you.");
    } else if parts[0] == "welcome" {
        say(who, `Welcome. The town gave you ${FIRST_CREDITS} credits.`);
    } else {
        say(who, "You have your credits back.");
    }
    emit_event("settlers.traded", parts[0], who, ());
    shows(who);
}

fn refused(number, reason) {
    let order = table_get("orders", number);
    if order == () { return; }
    table_remove("orders", number);
    let parts = order.split(" ");
    let who = parse_int(parts[1]);
    // The settler gets the first credits the next time.
    if parts[0] == "welcome" {
        table_remove("settlers", permanent_id(who));
        add_fame(who, TOWN, -KNOWN);
    }
    say(who, switch reason {
        "money" => "You have too few credits.",
        // The setting `trade_approval_s` in `mod.toml` says how long a trade waits.
        "time" => "No answer came. Trades need the program settlers-server.",
        _ => `The trade was refused: ${reason}`,
    });
    emit_event("settlers.refused", `${parts[0]} ${reason}`, who, ());
    shows(who);
}

// The speeder of the settler, or `()` when it is not here.
fn speeder_of(who) {
    let own = table_get("speeders", permanent_id(who));
    if own == () { return (); }
    let craft = entity_of(parse_int(own));
    if craft == () || read_craft(craft) == () { return (); }
    craft
}

// The table changes at once, so a second press in the same moment brings no second speeder.
fn calls_speeder(who) {
    let own = permanent_id(who);
    if table_get("calls", own) != () { return; }
    if speeder_of(who) != () {
        say(who, "Your speeder is here already.");
        return;
    }
    table_set("calls", own, "1");
    create_craft(#{ vehicle: SPEEDER, near: who, x: 5, z: 1, key: who });
}

fn has_come(craft, who) {
    table_remove("calls", permanent_id(who));
    table_set("speeders", permanent_id(who), "" + permanent_id(craft));
    say(who, "Your speeder is here.");
}

// Nobody can send a speeder away while somebody sits in it.
fn stores_speeder(who) {
    let craft = speeder_of(who);
    if craft == () { return; }
    for seat in read_craft_seats(craft) {
        if seat.occupant != () {
            say(who, "Somebody sits in your speeder.");
            return;
        }
    }
    remove_craft(craft);
    table_remove("speeders", permanent_id(who));
    say(who, "Your speeder is gone.");
}

// The ship that the settler steers and that has a place for the engine, or `()`.
fn ship_of(who) {
    for craft in list_crafts() {
        let own = read_craft(craft);
        if own == () || own.pilot != who { continue; }
        for part in read_craft_parts(craft) {
            if part.hardpoint == ENGINE_PLACE { return craft; }
        }
    }
    ()
}

fn buys_engine(who) {
    let ship = ship_of(who);
    if ship == () {
        say(who, "Sit down at the controls of a ship with two engines first.");
        return;
    }
    asks(who, "engine", ship, [#{ from: who, credits: ENGINE_PRICE }]);
}

// The speeder cannot come, or the engine did not fit after all.
fn not_changed(craft, ctx) {
    switch ctx.data["request"] {
        "create" => {
            let who = parse_int(ctx.data["key"]);
            table_remove("calls", permanent_id(who));
            say(who, "Your speeder cannot come here.");
        },
        "refit" => gives_back(craft),
    }
}

// The one who paid for the engine gets the credits back, also when somebody else steers the ship
// now or nobody does.
fn gives_back(ship) {
    let paid = table_get("fittings", ship);
    if paid == () { return; }
    table_remove("fittings", ship);
    let who = parse_int(paid);
    asks(who, "refund", 0, [#{ to: who, credits: ENGINE_PRICE }]);
}
