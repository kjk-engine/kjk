// Tier-2 Cold Event Script sample: Bounty Board (`engine_api = "0.2"`).
//
// Top-level constants are evaluated once at load time and stay resident in the
// pooled Scope across calls (`scope.rewind(init_const_count)`).
const BASE_REWARD = 500;
const BONUS_STEP = 150;
const MAX_CONTRACT_TIER = 5;

fn on_module_enter(ctx) {
    let visits = kv_get("visits");
    let next = if visits == () { 1 } else { visits + 1 };
    kv_set("visits", next);
    kv_set("last_module", ctx.module_tag);
}

// What a bounty is worth. A mod that knows the prices is asked, if the profile has one.
fn price_of(reward) {
    if !service_has("kjk.bounty_prices@1") { return reward; }
    parse_int(service_call("kjk.bounty_prices@1", "price", reward.to_string()))
}

fn on_entity_death(ctx) {
    let completed = kv_get_synced("bounty.public.completed");
    let next_completed = if completed == () { 1 } else { completed + 1 };
    let tier = clamp_i(next_completed, 1, MAX_CONTRACT_TIER);
    let roll = rng_u32() % 100;
    let reward = price_of(BASE_REWARD + tier * BONUS_STEP + roll);

    let credits = kv_get("bounty.credits");
    let total_credits = if credits == () { reward } else { credits + reward };

    kv_set("bounty.credits", total_credits);
    kv_set_synced("bounty.public.completed", next_completed);
    kv_set_synced("bounty.public.last_target", ctx.victim_tag);
    emit_event("bounty.claimed", ctx.victim_tag);
    emit_notice(1, ctx.victim_tag);
}

fn on_dialog_cond(ctx) {
    // Conversations ask `has_bounty` (`[scripts].conditions` in `mod.toml`). The function can
    // only read. It checks if at least one bounty was completed.
    let completed = kv_get_synced("bounty.public.completed");
    completed != () && completed > 0
}

fn on_dialog_action(ctx) {
    if ctx.tag == "bounty_reset_board" {
        kv_set_synced("bounty.public.completed", 0);
        emit_event("bounty.reset", "board");
    }
}

fn on_quest_stage(ctx) {
    kv_set("quest." + ctx.quest + ".stage", ctx.stage);
}

fn on_event(ctx) {
    let seen = kv_get("events.seen");
    let next = if seen == () { 1 } else { seen + 1 };
    kv_set("events.seen", next);
    kv_set("events.last_topic", ctx.topic);
}

fn on_save_upgrade(from_schema, to_schema) {
    // Upgrade legacy/v1 bounty counts to v2 schema with synced HUD mirror.
    if from_schema < 2 || from_schema == 4294967295 {
        let old = kv_get("legacy_bounties");
        if old != () {
            kv_set_synced("bounty.public.completed", old);
            kv_remove("legacy_bounties");
        }
        kv_set("schema.upgraded_to", to_schema);
    }
}
