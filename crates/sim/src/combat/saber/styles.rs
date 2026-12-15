//! Mod lightsaber style digest helper (data types live in [`sim_world::saber::styles`]).

pub use sim_world::saber::styles::*;

/// Feeds `styles` into `hasher`: every style's ID, base style, skeleton,
/// multipliers, rows and key, in order.
pub fn digest(styles: &ModStyles, hasher: &mut blake3::Hasher) {
    let text = |hasher: &mut blake3::Hasher, text: &str| {
        hasher.update(&(text.len() as u32).to_le_bytes());
        hasher.update(text.as_bytes());
    };
    hasher.update(b"styles");
    hasher.update(&(styles.styles().len() as u32).to_le_bytes());
    for style in styles.styles() {
        text(hasher, &style.id);
        text(hasher, &style.skeleton);
        hasher.update(&[style.base as u8, u8::from(style.who.player)]);
        for permille in [
            style.moves.damage_permille,
            style.moves.swing_time_permille,
            style.moves.block_cost_permille,
        ] {
            hasher.update(&permille.to_le_bytes());
        }
        for names in [&style.who.templates, &style.who.tags] {
            hasher.update(&(names.len() as u32).to_le_bytes());
            for name in names {
                text(hasher, name);
            }
        }
        hasher.update(&style.key.priority.to_le_bytes());
        hasher.update(&style.key.mod_index.to_le_bytes());
        hasher.update(&style.key.entry.to_le_bytes());
        hasher.update(&(style.unlock_feat_rows.len() as u32).to_le_bytes());
        for &row in &style.unlock_feat_rows {
            hasher.update(&row.to_le_bytes());
        }
        if let Some(name) = &style.display_name {
            hasher.update(&[1]);
            text(hasher, name);
        } else {
            hasher.update(&[0]);
        }
        if let Some(rgb) = style.hud_color {
            hasher.update(&[1, rgb[0], rgb[1], rgb[2]]);
        } else {
            hasher.update(&[0]);
        }
    }
}
