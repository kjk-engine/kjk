//! The version each change to a format saves hold arrived in, by the name
//! of its bump file (`bumps/README.md`): a decoder reads the layout before
//! it with `if input.since(crate::since::<format>::<NAME>)`: the version of
//! that format the bytes are in, wherever in a save they lie. A pending
//! bump's comes from the build script (`crate::pending::since`); the merge's
//! pin (`cargo xtask pin`) writes its number here. A format with no bump
//! pending re-exports nothing, hence the `allow`s.

pub mod save {
    pub const CLAUDE_TSL_DANTOOINE: crate::Since = crate::Since(crate::Stored::Save, 60);
    pub const CLAUDE_TSL_NAR_SHADDAA: crate::Since = crate::Since(crate::Stored::Save, 61);
    pub const CLAUDE_TSL_ONDERON: crate::Since = crate::Since(crate::Stored::Save, 62);
    pub const CLAUDE_TSL_TELOS: crate::Since = crate::Since(crate::Stored::Save, 63);
    pub const SAVE_MIGRATIONS: crate::Since = crate::Since(crate::Stored::Save, 64);
    pub const TSL_BUGS: crate::Since = crate::Since(crate::Stored::Save, 65);
    pub const CLAUDE_TSL_FINALE_2: crate::Since = crate::Since(crate::Stored::Save, 66);
    pub const COOP_PLAYTEST_FIXES: crate::Since = crate::Since(crate::Stored::Save, 67);
    pub const FEAT_CYCLE: crate::Since = crate::Since(crate::Stored::Save, 68);
    pub const ITEM_CYCLE: crate::Since = crate::Since(crate::Stored::Save, 69);
    pub const COMPANION_KEPT_ITEMS: crate::Since = crate::Since(crate::Stored::Save, 70);
    pub const DRIVEN_AI_DEFERRED: crate::Since = crate::Since(crate::Stored::Save, 71);
    pub const CLAUDE_SAVE_RECONCILE: crate::Since = crate::Since(crate::Stored::Save, 72);
    pub const REEL_NOTES: crate::Since = crate::Since(crate::Stored::Save, 73);
    pub const REPUTATION_HELD: crate::Since = crate::Since(crate::Stored::Save, 74);
    pub const SITH_BASE_FIXES: crate::Since = crate::Since(crate::Stored::Save, 75);
    pub const MOD_ROUTINES: crate::Since = crate::Since(crate::Stored::Save, 76);
    pub const MOD_ROUTINES_2: crate::Since = crate::Since(crate::Stored::Save, 77);
    pub const CLAUDE_K1_ROUTINES: crate::Since = crate::Since(crate::Stored::Save, 78);
    pub const CLAUDE_KREIA_HAND: crate::Since = crate::Since(crate::Stored::Save, 79);
    pub const FIX_JEDI_FROM_THE_START: crate::Since = crate::Since(crate::Stored::Save, 80);
    pub const ISSUE_317: crate::Since = crate::Since(crate::Stored::Save, 81);
    pub const SIM_STANCE_SETS: crate::Since = crate::Since(crate::Stored::Save, 82);
    pub const FIX_ISSUE_366: crate::Since = crate::Since(crate::Stored::Save, 83);
    pub const FIX_TSL_INFLUENCE_TRIGGERS: crate::Since = crate::Since(crate::Stored::Save, 84);
    pub const FIX_FORCE_CYCLE: crate::Since = crate::Since(crate::Stored::Save, 85);
    pub const FEAT_ACTION_BAR: crate::Since = crate::Since(crate::Stored::Save, 86);
    pub const FIX_UI_RULES: crate::Since = crate::Since(crate::Stored::Save, 87);
    pub const FEAT_ADVANCED_COMBAT: crate::Since = crate::Since(crate::Stored::Save, 88);
    pub const FEAT_ADVANCED_PACING: crate::Since = crate::Since(crate::Stored::Save, 89);
    pub const FEAT_TARGETED_BLOCKS: crate::Since = crate::Since(crate::Stored::Save, 90);
    pub const FEAT_STUN_SAVES: crate::Since = crate::Since(crate::Stored::Save, 91);
    pub const FIX_WEAPONS_MINES_2026_11_20: crate::Since = crate::Since(crate::Stored::Save, 92);
    pub const K2_COMPANIONS_FORCE: crate::Since = crate::Since(crate::Stored::Save, 93);
    pub const FIX_TACH_SCREAMS: crate::Since = crate::Since(crate::Stored::Save, 94);
    pub const FIX_648: crate::Since = crate::Since(crate::Stored::Save, 95);
    pub const FEAT_COOP_SHARED_TALK: crate::Since = crate::Since(crate::Stored::Save, 96);
    pub const CONSOLE_MOD_COMMANDS: crate::Since = crate::Since(crate::Stored::Save, 97);
    pub const MOD_COMPAT_2026_11_28: crate::Since = crate::Since(crate::Stored::Save, 98);
    pub const FEAT_MISSING_FEATS: crate::Since = crate::Since(crate::Stored::Save, 99);
    pub const FIX_STORY_BUGS_2026_12_01: crate::Since = crate::Since(crate::Stored::Save, 100);
    pub const AI_CHOICES: crate::Since = crate::Since(crate::Stored::Save, 101);
    pub const TSL_CUTSCENE_VALIDATION: crate::Since = crate::Since(crate::Stored::Save, 102);
    pub const FIX_1003_NOT_REORIENTING: crate::Since = crate::Since(crate::Stored::Save, 103);
    pub const FIX_MANAAN_BUGS: crate::Since = crate::Since(crate::Stored::Save, 104);
    pub const SAVE_POWER_FEAT_LABELS: crate::Since = crate::Since(crate::Stored::Save, 105);
    pub const DISCORD_COMBAT_FORCE_RULES_2026_12_05: crate::Since =
        crate::Since(crate::Stored::Save, 106);
    pub const PERAGUS_TELOS_2026_12_04: crate::Since = crate::Since(crate::Stored::Save, 107);
    pub const PHASE4_MOD_STATE_AND_MANIFEST: crate::Since = crate::Since(crate::Stored::Save, 108);
    pub const PHASE5_9G_FORCE_RULES: crate::Since = crate::Since(crate::Stored::Save, 109);
    pub const VANILLA_IMPORT_PHASE_2A_STORY: crate::Since = crate::Since(crate::Stored::Save, 110);
    pub const FIX_NPC_CONVERSATION_CAMERA: crate::Since = crate::Since(crate::Stored::Save, 111);
    pub const M4_WORLD_STREAMING: crate::Since = crate::Since(crate::Stored::Save, 112);
    pub const CLASSIC_FORCE_PUSH: crate::Since = crate::Since(crate::Stored::Save, 113);
    pub const FEAT_M5_CELLS: crate::Since = crate::Since(crate::Stored::Save, 114);
    pub const FIX_MISSING_SAEDHE_AND_CONVERSATION_FACING: crate::Since =
        crate::Since(crate::Stored::Save, 115);
    pub const EFFECT_SUBTYPES: crate::Since = crate::Since(crate::Stored::Save, 116);
    #[allow(unused_imports)]
    pub use crate::pending::since::save::*;
}

pub mod snapshot {
    pub const REMOTE_DROID: crate::Since = crate::Since(crate::Stored::Snapshot, 73);
    pub const CLAUDE_ITEMS_LOAD: crate::Since = crate::Since(crate::Stored::Snapshot, 74);
    pub const CLAUDE_UI_ISSUES: crate::Since = crate::Since(crate::Stored::Snapshot, 75);
    pub const FEAT_CYCLE: crate::Since = crate::Since(crate::Stored::Snapshot, 76);
    pub const ITEM_CYCLE: crate::Since = crate::Since(crate::Stored::Snapshot, 77);
    pub const DROID_FEEL: crate::Since = crate::Since(crate::Stored::Snapshot, 78);
    pub const CLAUDE_SAVE_RECONCILE: crate::Since = crate::Since(crate::Stored::Snapshot, 79);
    pub const REEL_NOTES: crate::Since = crate::Since(crate::Stored::Snapshot, 80);
    pub const TUSKEN_STANDING: crate::Since = crate::Since(crate::Stored::Snapshot, 81);
    pub const SITH_BASE_FIXES: crate::Since = crate::Since(crate::Stored::Snapshot, 82);
    pub const MOD_ROUTINES: crate::Since = crate::Since(crate::Stored::Snapshot, 83);
    pub const MOD_ROUTINES_2: crate::Since = crate::Since(crate::Stored::Snapshot, 84);
    pub const CLAUDE_K1_ROUTINES: crate::Since = crate::Since(crate::Stored::Snapshot, 85);
    pub const BR_COMBAT: crate::Since = crate::Since(crate::Stored::Snapshot, 86);
    pub const CLAUDE_BR_TSL_STORY: crate::Since = crate::Since(crate::Stored::Snapshot, 87);
    pub const CLAUDE_BR8_ISSUE_209: crate::Since = crate::Since(crate::Stored::Snapshot, 88);
    pub const BR9_KNOWN: crate::Since = crate::Since(crate::Stored::Snapshot, 89);
    pub const BR9_PARTY: crate::Since = crate::Since(crate::Stored::Snapshot, 90);
    pub const BR9B_TSL: crate::Since = crate::Since(crate::Stored::Snapshot, 91);
    pub const FEAT_DYNAMIC_CROSSHAIR: crate::Since = crate::Since(crate::Stored::Snapshot, 92);
    pub const FIX_ISSUE_280: crate::Since = crate::Since(crate::Stored::Snapshot, 93);
    pub const EMPTY_CONTAINERS: crate::Since = crate::Since(crate::Stored::Snapshot, 94);
    pub const SABER_MODES: crate::Since = crate::Since(crate::Stored::Snapshot, 95);
    pub const SIM_STANCE_SETS: crate::Since = crate::Since(crate::Stored::Snapshot, 96);
    pub const STANCE_PARRIES: crate::Since = crate::Since(crate::Stored::Snapshot, 97);
    pub const FEAT_STEALTH_DRAW: crate::Since = crate::Since(crate::Stored::Snapshot, 98);
    pub const FIX_FORCE_CYCLE: crate::Since = crate::Since(crate::Stored::Snapshot, 99);
    pub const FEAT_ACTION_BAR: crate::Since = crate::Since(crate::Stored::Snapshot, 100);
    pub const FEAT_READIED_GRENADE: crate::Since = crate::Since(crate::Stored::Snapshot, 101);
    pub const FIX_UI_RULES: crate::Since = crate::Since(crate::Stored::Snapshot, 102);
    pub const FIX_COMBAT_FEEL: crate::Since = crate::Since(crate::Stored::Snapshot, 103);
    pub const FEAT_ADVANCED_COMBAT: crate::Since = crate::Since(crate::Stored::Snapshot, 104);
    pub const FEAT_ADVANCED_PACING: crate::Since = crate::Since(crate::Stored::Snapshot, 105);
    pub const FEAT_TARGETED_BLOCKS: crate::Since = crate::Since(crate::Stored::Snapshot, 106);
    pub const FIX_BUG_REPORTS_2026_11_17: crate::Since = crate::Since(crate::Stored::Snapshot, 107);
    pub const FEAT_FORCE_SCREAM_EARS: crate::Since = crate::Since(crate::Stored::Snapshot, 108);
    pub const FEAT_POWER_ROWS: crate::Since = crate::Since(crate::Stored::Snapshot, 109);
    pub const FEAT_ACTION_BAR_TEN_SLOTS: crate::Since = crate::Since(crate::Stored::Snapshot, 110);
    pub const FEAT_BLASTERS_AGAINST_JEDI: crate::Since = crate::Since(crate::Stored::Snapshot, 111);
    pub const FEAT_DAMAGE_MULTIPLIERS: crate::Since = crate::Since(crate::Stored::Snapshot, 112);
    pub const FEAT_GUNPLAY_AIM: crate::Since = crate::Since(crate::Stored::Snapshot, 113);
    pub const FEAT_UNARMED_GRAPPLES: crate::Since = crate::Since(crate::Stored::Snapshot, 114);
    pub const FEAT_UNARMED_KICKS: crate::Since = crate::Since(crate::Stored::Snapshot, 115);
    pub const FEAT_UNARMED_PLAYTEST: crate::Since = crate::Since(crate::Stored::Snapshot, 116);
    pub const FEAT_STUN_SAVES: crate::Since = crate::Since(crate::Stored::Snapshot, 117);
    pub const FEAT_BATON_SWINGS: crate::Since = crate::Since(crate::Stored::Snapshot, 118);
    pub const FIX_SONIC_EMITTER_BAR: crate::Since = crate::Since(crate::Stored::Snapshot, 119);
    pub const FEAT_COOP_SHARED_TALK: crate::Since = crate::Since(crate::Stored::Snapshot, 120);
    pub const FIX_BUFF_BARS: crate::Since = crate::Since(crate::Stored::Snapshot, 121);
    pub const FEAT_COOP_NET_OVERHAUL: crate::Since = crate::Since(crate::Stored::Snapshot, 122);
    pub const CONSOLE: crate::Since = crate::Since(crate::Stored::Snapshot, 123);
    pub const MOD_COMPAT_2026_11_28: crate::Since = crate::Since(crate::Stored::Snapshot, 124);
    pub const FEAT_MISSING_FEATS: crate::Since = crate::Since(crate::Stored::Snapshot, 125);
    pub const SCRIPTED_NAVIGATION_OVERHAUL: crate::Since =
        crate::Since(crate::Stored::Snapshot, 126);
    pub const AI_CHOICES: crate::Since = crate::Since(crate::Stored::Snapshot, 127);
    pub const FORCE_REBALANCE_FIXES: crate::Since = crate::Since(crate::Stored::Snapshot, 128);
    pub const FORCE_REBALANCE_POINTS: crate::Since = crate::Since(crate::Stored::Snapshot, 129);
    pub const DOOR_REOPEN_QUIET: crate::Since = crate::Since(crate::Stored::Snapshot, 130);
    pub const CUTSCENE_FIXES: crate::Since = crate::Since(crate::Stored::Snapshot, 131);
    pub const DISCORD_COMBAT_FORCE_RULES_2026_12_05: crate::Since =
        crate::Since(crate::Stored::Snapshot, 132);
    pub const PERAGUS_TELOS_2026_12_04: crate::Since = crate::Since(crate::Stored::Snapshot, 133);
    pub const FIX_1052: crate::Since = crate::Since(crate::Stored::Snapshot, 134);
    pub const STREAMED_FORCE_CHANNELS: crate::Since = crate::Since(crate::Stored::Snapshot, 135);
    pub const POWER_REGISTRY_CHANNEL_ROW: crate::Since = crate::Since(crate::Stored::Snapshot, 136);
    pub const FEAT_MODDING_PHASE_2B: crate::Since = crate::Since(crate::Stored::Snapshot, 137);
    pub const FEAT_UNARMED_CONTROLS: crate::Since = crate::Since(crate::Stored::Snapshot, 138);
    pub const FIX_SEATED_LYING_SCENES: crate::Since = crate::Since(crate::Stored::Snapshot, 139);
    pub const DYNAMIC_CAMERA_MEDPAC: crate::Since = crate::Since(crate::Stored::Snapshot, 140);
    pub const HYBRID_SABER_BLASTER_SHOTS: crate::Since = crate::Since(crate::Stored::Snapshot, 141);
    pub const PHASE4_MOD_STATE_AND_MANIFEST: crate::Since =
        crate::Since(crate::Stored::Snapshot, 142);
    pub const PHASE5_1_STAGE_REPLACE_PAUSE: crate::Since =
        crate::Since(crate::Stored::Snapshot, 143);
    pub const PHASE5_4_ODYSSEY_ANIM_NAV: crate::Since = crate::Since(crate::Stored::Snapshot, 144);
    pub const PHASE5_7A_RUNTIME_COOP_AI: crate::Since = crate::Since(crate::Stored::Snapshot, 145);
    pub const PHASE5_9C_MODE_SWITCH: crate::Since = crate::Since(crate::Stored::Snapshot, 146);
    pub const PHASE5_9D_COOP_CLASSIC: crate::Since = crate::Since(crate::Stored::Snapshot, 147);
    pub const PHASE5_9G_FORCE_RULES: crate::Since = crate::Since(crate::Stored::Snapshot, 148);
    pub const PHASE5_9H_COMBAT_RULES: crate::Since = crate::Since(crate::Stored::Snapshot, 149);
    pub const PORT_KJK_STUDIO_NAV_LINKS: crate::Since = crate::Since(crate::Stored::Snapshot, 150);
    pub const HELD_FLAGS_WIDE: crate::Since = crate::Since(crate::Stored::Snapshot, 151);
    pub const BUG_FIXES_2026_12_11: crate::Since = crate::Since(crate::Stored::Snapshot, 152);
    pub const VANILLA_IMPORT_PHASE_2B_STORY: crate::Since =
        crate::Since(crate::Stored::Snapshot, 153);
    pub const FIX_NPC_CONVERSATION_CAMERA: crate::Since =
        crate::Since(crate::Stored::Snapshot, 154);
    pub const FIX_KATA_HITS: crate::Since = crate::Since(crate::Stored::Snapshot, 155);
    pub const SABER_POSE_SPEED: crate::Since = crate::Since(crate::Stored::Snapshot, 156);
    pub const MINE_KIT_PICK: crate::Since = crate::Since(crate::Stored::Snapshot, 157);
    pub const M4_WORLD_STREAMING: crate::Since = crate::Since(crate::Stored::Snapshot, 158);
    pub const EFFECT_SUBTYPES: crate::Since = crate::Since(crate::Stored::Snapshot, 159);
    #[allow(unused_imports)]
    pub use crate::pending::since::snapshot::*;
}

pub mod pack {
    pub const CLAUDE_TSL_FINALE: crate::Since = crate::Since(crate::Stored::Pack, 21);
    pub const CLAUDE_BODIES_COLLISION: crate::Since = crate::Since(crate::Stored::Pack, 22);
    pub const COMPANION_THROWS: crate::Since = crate::Since(crate::Stored::Pack, 23);
    pub const FIX_UI_RULES: crate::Since = crate::Since(crate::Stored::Pack, 24);
    pub const FEAT_POWER_ROWS: crate::Since = crate::Since(crate::Stored::Pack, 25);
    pub const FIX_1003_NOT_REORIENTING: crate::Since = crate::Since(crate::Stored::Pack, 26);
    pub const TRUE_SITH_ASSASSINS: crate::Since = crate::Since(crate::Stored::Pack, 27);
    pub const FIX_HOOD_AND_LEKKU_CLOTH: crate::Since = crate::Since(crate::Stored::Pack, 28);
    pub const FIX_B4D4_PORTRAIT: crate::Since = crate::Since(crate::Stored::Pack, 29);
    #[allow(unused_imports)]
    pub use crate::pending::since::pack::*;
}
