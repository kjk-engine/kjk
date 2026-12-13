//! The common mods, as a save shows them: the globals and modules each
//! adds (`docs/VANILLA-SAVES.md`, "Mods"). The import names the mod that
//! probably added a global or a module that the other side lacks.

/// The mods' names, as the report gives them.
pub const TSLRCM: &str = "TSLRCM (The Sith Lords Restored Content Mod)";
pub const M478EP: &str = "the M4-78 Enhancement Project";
pub const K1CP: &str = "K1CP (the KOTOR 1 Community Patch)";
pub const K1R: &str = "K1R (KOTOR 1 Restoration)";

/// A mod: its name, the globals it adds, the name prefixes of the globals
/// it adds, and the modules it adds.
struct Mod {
    name: &'static str,
    globals: &'static [&'static str],
    prefixes: &'static [&'static str],
    modules: &'static [&'static str],
}

const MODS: [Mod; 4] = [
    Mod {
        name: TSLRCM,
        globals: &[
            "262tel_hand_send",
            "cut_bao_g0t0_3",
            "cut_dxun_repair",
            "cut_hk47_vs_hk50",
            "000_atton_forms",
            "000_atton_learn",
            "000_bao_learn",
            "000_bao_mand_pc",
            "000_before_visas_trn",
            "000_chano_dead",
            "000_clans_gath",
            "000_disciple_found",
            "000_duel_fail_2",
            "000_hand_jedi_align",
            "000_hk47_memory",
            "000_hk_50_encounter",
            "000_hk_part",
            "000_hk_torture",
            "000_kaevee_dead",
            "000_lairgrek_dead",
            "000_mand_dead",
            "000_mira_forms",
            "000_mira_learn",
            "000_remote_dead",
            "000_skillbest_lvl",
            "000_skillworst_lvl",
            "000_t1n1_dead",
            "000_t3_astro_fix",
            "000_visas_forms",
            "000_visas_learn",
            "003_bao_fighttech",
            "003_bao_forms",
            "003_bao_techn",
            "003_bao_training",
            "003_mand_ship",
            "003_mand_trg",
            "003_pc_died_vis",
            "003_visas_training",
            "003_visas_trn_won",
            "201tel_hk50_spawn",
            "262_sis_dead",
            "262tel_hk_factory",
            "262tel_sis_stun",
            "298tel_droid_cut",
            "299tel_hk50_core",
            "299tel_hk51_active",
            "299tel_hk51_core",
            "300_zbyl_refix",
            "301_bao_tienn",
            "301nar_hk_spawn",
            "303nar_hk_spawn",
            "306nar_zhug",
            "401_dxn_repair",
            "501ond_hk_spawn",
            "503_inf_visa",
            "512ond_bst",
            "512ond_citi",
            "512ond_salv",
            "512ond_thug",
            "601dan_battle_start",
            "601dan_door_chose",
            "601dan_hk50_spawn",
            "650dan_masters_dead",
            "903_atton_sion",
            "906_atton_free",
            "906_handdisc_free",
            "906_visas_free",
        ],
        prefixes: &[],
        modules: &[
            "012ebo", "225tel", "235tel", "298tel", "299tel", "307nar", "350nar", "908mal",
            "909mal",
        ],
    },
    Mod {
        name: M478EP,
        globals: &[
            "801dro_first_enter",
            "000_kaah_dead",
            "000_m478_army",
            "000_m478_found",
            "000_t3_worked",
            "000_vash_dead",
            "221_droid_pet",
            "705kor_cutscene",
            "800_env_open",
            "800_partsquest",
            "800_rapidtransit",
            "800_telos_fuel",
            "800dro_m478_active",
            "802_c2dead",
            "802_infounit",
            "802_sithdroid_quest",
            "802dro_3items",
            "802dro_gasleak",
            "803_ans1",
            "8045_alt",
            "804_desdead",
            "804_export_bad",
            "804_holo",
            "804_i101",
            "804_i101_lie",
            "804_loading",
            "804_missdro",
            "804_missdro_q",
            "804_persuaded",
            "804_rddead",
            "804_robozombie",
            "804_rougeempl",
            "804_rumour",
            "804_telos_export",
            "804dro_mtn_scene",
            "804dro_partfound",
            "805_m4_status",
            "805_mute",
            "809dro_is18_talk",
            "desdone",
            "env_quest01",
            "i101_know",
            "k_powercore_check",
            "m478_cons_report",
            "m478_console_01",
            "m478_console_03",
            "m478_console_40",
            "m478_console_41",
            "m478_console_42",
            "m478_console_43",
            "m478_console_44",
            "m478_console_51",
            "m478_console_52",
            "m478_console_53",
            "m478_console_54",
            "m478_console_56",
            "m478_console_57",
            "m478_console_59",
            "m478_hiddenending",
            "rd_done",
            "station1",
            "station2",
            "station3",
            "station4",
            "testerdied",
            "testerdone",
            "testfight",
            "testingaccess",
        ],
        prefixes: &[],
        modules: &[
            "801dro", "802dro", "803dro", "804dro", "805dro", "806dro", "807dro", "808dro",
            "809dro",
        ],
    },
    Mod {
        name: K1CP,
        globals: &[],
        prefixes: &["k1cp_"],
        modules: &[],
    },
    Mod {
        name: K1R,
        globals: &[
            "unk_puzm_state",
            "unk_puzm_talk",
            "unk_puzs_state",
            "unk_puzs_talk",
            "unk_puzb_talk",
            "unk_puzb_done",
        ],
        prefixes: &["k1r_"],
        modules: &["tar_m03ac", "stunt_56b", "k1r_paztourney"],
    },
];

impl Mod {
    fn adds(&self, global: &str) -> bool {
        let global = global.to_ascii_lowercase();
        self.globals.contains(&global.as_str())
            || self
                .prefixes
                .iter()
                .any(|prefix| global.starts_with(prefix))
    }
}

/// The mod that probably added global `name`, if a known mod adds it.
pub fn of_global(name: &str) -> Option<&'static str> {
    MODS.iter()
        .find(|known| known.adds(name))
        .map(|known| known.name)
}

/// The mod that probably added module `name`, if a known mod adds it.
pub fn of_module(name: &str) -> Option<&'static str> {
    let name = name.to_ascii_lowercase();
    MODS.iter()
        .find(|known| known.modules.contains(&name.as_str()))
        .map(|known| known.name)
}
