// Cold event hooks of classic KOTOR combat.
//
// The rounds, the queue and the attack rolls run in the mod's WASM module,
// because a Rhai script may not run on every step. This script only counts
// what happens in an area, and tells the view module when a character
// dies, so the HUD can show it.

// The notice the view module reads when a character dies. Its payload is
// the victim's tag.
const NOTICE_DEATH = 3;

// Adds 1 to a counter that may not exist yet.
fn plus_one(value) {
    if value == () { 1 } else { value + 1 }
}

// A new area starts with no deaths counted.
fn on_module_enter(ctx) {
    kv_set("area.deaths", 0);
    kv_set("area.module", ctx.module_tag);
    let visits = plus_one(kv_get("areas.entered"));
    kv_set("areas.entered", visits);
}

// Counts each death in the area and over the whole game. The game pauses
// for a fallen party member in a later version, from the WASM module,
// because a Rhai hook cannot ask for a pause.
fn on_entity_death(ctx) {
    let deaths = plus_one(kv_get("area.deaths"));
    kv_set("area.deaths", deaths);
    let total = plus_one(kv_get_synced("rtwp.public.deaths"));
    kv_set_synced("rtwp.public.deaths", total);
    kv_set_synced("rtwp.public.last_victim", ctx.victim_tag);
    emit_event("rtwp.death", ctx.victim_tag);
    emit_notice(NOTICE_DEATH, ctx.victim_tag);
}
