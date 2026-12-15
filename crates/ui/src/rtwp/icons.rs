//! The icons of KOTOR 1 and KOTOR 2 that the HUD shows for feats, Force
//! powers, TSL Forms and consumables.
//!
//! Each name is a texture of the games' `swpc_tex_gui.erf`. A feat's icon is
//! the `icon` column of `feat.2da`, and KOTOR 1 and KOTOR 2 name it
//! differently (`i_flurry01` and `if_flurry01`). A Force power's or a Form's
//! icon is the `iconresref` column of `spells.2da`, which both games share.
//! A consumable's icon is the icon of the item template that the engine's
//! own HUD shows for that kind of item. A row without an icon of its own
//! shows a picture that both games have.

/// Fallback cursor textures shared by KOTOR 1 and KOTOR 2.
const CURSOR_DEFAULT: &str = "gui_mp_defaultu";
const CURSOR_SELECT: &str = "gui_mp_selectu";
const CURSOR_USE: &str = "gui_mp_useu";

/// Queue slot kind codes.
pub mod slot_kind {
    pub const ATTACK: u8 = 1;
    pub const FEAT: u8 = 2;
    pub const POWER: u8 = 3;
    pub const ITEM: u8 = 4;
    pub const MOVE: u8 = 5;
    pub const SWAP: u8 = 6;
}

/// The attack icon of the action menu. Both games have it.
const ATTACK_ICON: &str = "i_attack";

/// The icon of a queue slot `(kind, row)` in KOTOR 2 when `tsl` is true and
/// in KOTOR 1 otherwise.
pub fn slot_icon(kind: u8, row: u16, tsl: bool) -> &'static str {
    match kind {
        slot_kind::ATTACK => ATTACK_ICON,
        slot_kind::FEAT => feat_icon(row, tsl),
        slot_kind::POWER => power_icon(row),
        slot_kind::ITEM => consumable_icon(row as u8),
        slot_kind::MOVE => CURSOR_DEFAULT,
        slot_kind::SWAP => CURSOR_SELECT,
        _ => "",
    }
}

/// `feat.2da` rows of the active combat feats with their KOTOR 1 and KOTOR 2
/// icons.
const FEAT_ICONS: [(u16, &str, &str); 22] = [
    (28, "i_pattack01", "if_pattack01"),
    (17, "i_pattack02", "if_pattack02"),
    (83, "i_pattack03", "if_pattack03"),
    (29, "i_pshot01", "if_pshot01"),
    (18, "i_pshot02", "if_pshot02"),
    (82, "i_pshot03", "if_pshot03"),
    (11, "i_flurry01", "if_flurry01"),
    (91, "i_flurry02", "if_flurry02"),
    (53, "i_flurry03", "if_flurry03"),
    (30, "i_rshot01", "if_rshot01"),
    (92, "i_rshot02", "if_rshot02"),
    (26, "i_rshot03", "if_rshot03"),
    (8, "i_crtstrk01", "if_crtstrk01"),
    (19, "i_crtstrk02", "if_crtstrk02"),
    (81, "i_crtstrk03", "if_crtstrk03"),
    (31, "i_sshot01", "if_sshot01"),
    (20, "i_sshot02", "if_sshot02"),
    (77, "i_sshot03", "if_sshot03"),
    (101, "i_jump01", "if_jump01"),
    (102, "i_jump02", "if_jump02"),
    (103, "i_jump03", "if_jump03"),
    // Shield Breaker exists only in KOTOR 2.
    (220, ATTACK_ICON, "if_shieldbreak"),
];

/// The icon of the combat feat of `feat.2da` row `row`.
pub fn feat_icon(row: u16, tsl: bool) -> &'static str {
    FEAT_ICONS
        .iter()
        .find(|&&(r, ..)| r == row)
        .map_or(ATTACK_ICON, |&(_, k1, k2)| if tsl { k2 } else { k1 })
}

/// The icon of the Force power or TSL Form of `spells.2da` row `row`.
pub fn power_icon(row: u16) -> &'static str {
    match row {
        // Burst of Speed, Knight Speed, Master Speed.
        8 => "ip_speedburst",
        34 => "ip_knightspeed",
        37 => "ip_masterspeed",
        // Cure, Heal, Master Heal.
        10 => "ip_cure",
        28 => "ip_heal",
        134 => "ip_masterheal",
        // Force Push, Force Whirlwind, Force Wave.
        23 => "ip_push",
        27 => "ip_whirlwind",
        26 => "ip_wave",
        // Shock, Force Lightning, Force Storm.
        43 => "ip_shock",
        35 => "ip_lightning",
        25 => "ip_storm",
        // Wound, Choke, Kill, and Force Crush (KOTOR 2).
        50 => "ip_wound",
        9 => "ip_choke",
        32 => "ip_kill",
        177 => "ip_forcecrush",
        // Drain Life, Death Field.
        15 => "ip_drainlife",
        11 => "ip_deathfield",
        // Fear, Horror, Insanity.
        16 => "ip_fear",
        30 => "ip_horror",
        31 => "ip_insanity",
        // Stun, Stasis, Stasis Field.
        46 => "ip_stun",
        29 => "ip_hold",
        44 => "ip_sleep",
        // Force Aura, Force Shield, Force Armor.
        18 => "ip_aura",
        24 => "ip_shield",
        17 => "ip_armor",
        // Force Valor, Knight Valor, Master Valor.
        22 => "ip_mind",
        33 => "ip_knightmind",
        36 => "ip_mastermind",
        // Energy Resistance, Improved Energy Resistance, Resist Force,
        // Force Immunity.
        42 => "ip_resistenergy1",
        40 => "ip_resistenergy2",
        41 => "ip_resistforce",
        20 => "ip_immunity",
        // Force Suppression, Force Breach.
        48 => "ip_surpress",
        19 => "ip_breach",
        // Slow, Affliction, Plague.
        45 => "ip_slow",
        7 => "ip_affliction",
        38 => "ip_plague",
        // Throw Lightsaber, Advanced Throw Lightsaber.
        49 => "ip_lsthrow",
        4 => "ip_advlsthrow",
        // Droid Stun, Droid Disable, Droid Destroy.
        47 => "ip_droidstun",
        12 => "ip_droiddisable",
        13 => "ip_droiddestroy",
        // KOTOR 2: Fury, Improved Fury, Master Fury, Force Barrier and
        // Battle Meditation.
        164 => "ip_fury01",
        165 => "ip_fury02",
        166 => "ip_fury03",
        135 => "ip_frcbarrier01",
        138 => "ip_battlemed01",
        // KOTOR 2: the 7 Lightsaber Forms.
        258 => "ifrm_saber01",
        259 => "ifrm_saber02",
        260 => "ifrm_saber03",
        261 => "ifrm_saber04",
        262 => "ifrm_saber05",
        263 => "ifrm_saber06",
        264 => "ifrm_saber07",
        // KOTOR 2: the 4 Force Forms.
        265 => "ifrm_force01",
        266 => "ifrm_force02",
        267 => "ifrm_force03",
        268 => "ifrm_force04",
        _ => CURSOR_USE,
    }
}

/// The icon of a consumable of `consumable_kind` `kind`. Medpacs, stims,
/// energy shields, grenades and repair kits show the icon of the item that
/// the engine's HUD uses for them (`g_i_medeqpmnt01`, `g_i_adrnaline001`,
/// `g_i_frarmbnds01`, `g_w_fraggren01` and `g_i_drdrepeqp001`).
pub fn consumable_icon(kind: u8) -> &'static str {
    match kind {
        1 => "ii_medeqpmnt_002",
        2 => "ii_adrnaline_001",
        3 => "ii_frarmbnds_001",
        4 => "iw_fraggren_001",
        5 => "ii_drdrepeqp_001",
        _ => CURSOR_USE,
    }
}
