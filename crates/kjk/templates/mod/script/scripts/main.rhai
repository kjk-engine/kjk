// Merchants give back 10 credits for each 100 credits that the player spends.

// The credits that count together, and what comes back for them.
const SPENT = 100;
const BACK = 10;

// Called after a player bought something from a merchant or sold something to one.
fn on_event(ctx) {
    // `kind` is "bought" or "sold".
    if ctx.data.kind != "bought" {
        return;
    }
    // The first one is the character of the player, and the second one is the merchant.
    let buyer = ctx.actors[0];

    // What was spent since the last time that something came back. The save keeps it.
    let spent = kv_get("spent");
    if spent == () {
        spent = 0;
    }
    spent += parse_int(ctx.data.price);
    let back = spent / SPENT * BACK;
    kv_set("spent", spent % SPENT);

    if back > 0 {
        // A part of a trade without `from` makes something new.
        request_trade(1, buyer, [#{ to: buyer, credits: back }]);
    }
}
