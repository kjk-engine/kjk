# Bounty Board (`samples/mods/bounty-board`)

Tier-2 cold event script reference mod targeting `engine_api = "0.2"`.

Demonstrates:
- Host-only hardened Rhai (`rhai = "=1.27.0"`) cold hooks (`on_module_enter`, `on_entity_death`, `on_dialog_cond`, `on_dialog_action`, `on_quest_stage`, `on_event`, `on_save_upgrade`)
- Frozen top-level constants preserved across calls via pooled `Scope::rewind`
- Unified `ModKvStore` (`authority_only` + `all_peers` HUD-readable keys + `exported_prefixes`)
- Isolated per-mod deterministic `rng_u32()` and lossless `ModEventBus` (`emit_event`)
- A question to a service of another mod (`service_has`, `service_call`): the sample Bounty Prices (`samples/mods/bounty-prices`) says what a bounty is worth
- A condition of conversations that the script answers (`conditions = ["has_bounty"]`)
- Atomic `ColdCx` rollback on script fault and save-schema upgrade (`schema_version = 2`)
