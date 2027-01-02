// Garage: a screen that sells parts for the vehicle in which the player sits
// (ui/screens/garage.toml).
//
// An order goes on in three steps. The player presses the button, and the script asks for the
// credits with `request_trade`. When the credits are paid, it asks for the new part with
// `refit_craft_part`. When the part does not fit, the player gets the credits back.

// Each row of the screen is a part and the hardpoint that it goes to. The records of the parts are
// in `records/parts.rec.toml`. The hardpoints are those of the courier and of the speeder bike of
// kjk, and other vehicles can have the same ones.
const GOODS = [
    #{ part: "garage:part/racing_engine", hardpoint: "engine_left", name: "Racing engine", at: "Left engine", price: 4800 },
    #{ part: "garage:part/racing_engine", hardpoint: "engine_right", name: "Racing engine", at: "Right engine", price: 4800 },
    #{ part: "garage:part/strong_shield", hardpoint: "shield", name: "Strong shield generator", at: "Shield", price: 3500 },
    #{ part: "garage:part/quick_cannon", hardpoint: "gun_left", name: "Quick laser cannon", at: "Left gun", price: 2400 },
    #{ part: "garage:part/quick_cannon", hardpoint: "gun_right", name: "Quick laser cannon", at: "Right gun", price: 2400 },
    #{ part: "garage:part/street_booster", hardpoint: "booster", name: "Street booster", at: "Booster", price: 1200 },
];

// A vehicle stands still below this speed, in metres per second.
const STANDS_M_S = 1.0;
// The game refuses a part in the tick after the script asked for it. After this many ticks the part
// is in the vehicle for certain.
const FITS_AFTER = 5;

fn say(who, text) { set_screen_value(who, "said", text); }

// The vehicle in which the character sits, or `()`.
fn vehicle_of(who) {
    for craft in list_crafts() {
        for seat in read_craft_seats(craft) {
            if seat.occupant == who { return craft; }
        }
    }
    ()
}

fn stands_still(craft) {
    let own = read_craft(craft);
    let fast = own.vel_x * own.vel_x + own.vel_y * own.vel_y + own.vel_z * own.vel_z;
    fast < STANDS_M_S * STANDS_M_S
}

fn has_part(parts, good) {
    for own in parts {
        if own.hardpoint == good.hardpoint && own.part == good.part { return true; }
    }
    false
}

// All goods. The last column says which of them the vehicle has already. `coming` is the number of
// the good that goes into the vehicle in this tick, or -1.
fn send_goods(who, coming) {
    let craft = vehicle_of(who);
    let fitted = if craft == () { [] } else { read_craft_parts(craft) };
    let rows = [];
    for (good, number) in GOODS {
        let mark = if number == coming || has_part(fitted, good) { "fitted" } else { "" };
        rows.push(#{ key: number, cells: [good.name, good.at, good.price, mark] });
    }
    send_page(who, #{ table: "goods", first: 0, total: rows.len(), rows: rows });
}

// The name under which the script keeps the order for a vehicle. It is also the number of the
// trade.
fn key_of(craft) { "order." + craft }

// An order is a text with the player, the number of the good and the tick in which it was paid. The
// tick is 0 until then.
fn order_of(craft) {
    let order = kv_get(key_of(craft));
    if order == () { return (); }
    let words = order.split(" ");
    #{ who: parse_int(words[0]), number: parse_int(words[1]), paid: parse_int(words[2]) }
}

fn buys(who, data, tick) {
    if data.key == () {
        say(who, "Choose a part first.");
        return;
    }
    let craft = vehicle_of(who);
    if craft == () {
        say(who, "Sit in a vehicle first.");
        return;
    }
    if !stands_still(craft) {
        say(who, "Stop the vehicle first.");
        return;
    }
    let order = order_of(craft);
    if order != () && (order.paid == 0 || tick < order.paid + FITS_AFTER) {
        say(who, "The garage is still working on this vehicle.");
        return;
    }
    // The player can change the game's files, so the script checks the number.
    let number = parse_int(data.key);
    if number < 0 || number >= GOODS.len() { return; }
    let good = GOODS[number];
    if has_part(read_craft_parts(craft), good) {
        say(who, "The vehicle has this part already.");
        return;
    }
    kv_set(key_of(craft), `${who} ${number} 0`);
    // A part of a trade without `to` disappears from the world. The garage is no character.
    request_trade(craft, who, [#{ from: who, credits: good.price }]);
}

// The credits are paid, and the part goes into the vehicle.
fn is_paid(craft, tick) {
    let order = order_of(craft);
    if order == () { return; }
    let good = GOODS[order.number];
    kv_set(key_of(craft), `${order.who} ${order.number} ${tick}`);
    refit_craft_part(craft, good.hardpoint, good.part);
    say(order.who, `You paid ${good.price} credits.`);
    send_goods(order.who, order.number);
}

fn is_not_paid(craft, reason) {
    let order = order_of(craft);
    if order == () { return; }
    kv_remove(key_of(craft));
    say(order.who, if reason == "money" { "You have too few credits." } else { "The garage did not get your credits." });
}

// The part does not fit, so the player gets the credits back. This trade has the number 0, which is
// no vehicle, and nothing happens when it is accepted.
fn does_not_fit(craft) {
    let order = order_of(craft);
    if order == () { return; }
    kv_remove(key_of(craft));
    request_trade(0, order.who, [#{ to: order.who, credits: GOODS[order.number].price }]);
    say(order.who, "This part does not fit the vehicle. You have your credits back.");
    send_goods(order.who, -1);
}

fn on_event(ctx) {
    let who = ctx.actors[0];
    switch ctx.topic {
        "screen.page.asked" => send_goods(who, -1),
        "screen.pressed" => if ctx.data.control == "BTN_BUY" { buys(who, ctx.data, ctx.tick); },
        "trade.accepted" => if ctx.data["mod"] == "garage" { is_paid(parse_int(ctx.data.number), ctx.tick); },
        "trade.refused" => if ctx.data["mod"] == "garage" { is_not_paid(parse_int(ctx.data.number), ctx.data.reason); },
        "change.refused" => if ctx.data["mod"] == "garage" && ctx.data["request"] == "refit" { does_not_fit(who); },
    }
}
