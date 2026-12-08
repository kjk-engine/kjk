//! A companion drawn from what the party table keeps of it (issue 309).
//! Dark side Bastila's template (`p_bastilla004`) ships only in the Temple
//! Summit (`unk_m44ac`). A session that loads a save on the Star Forge
//! (`sta_m45aa`) has never opened that module, so it must draw her from
//! the party table's facts.

use fmt_odyssey::gff::Gff;
use sim::inventory::Held;
use sim::module::{Body, ObjectData};
use vfs::resolver::Resolver;

use super::{CreatureLoad, Kept, Placed, resolver};
use crate::probe_kit::{Checks, check, not_installed};

const TEMPLATE: &str = "p_bastilla004";
const OWN_MODULE: &str = "unk_m44ac";
const ELSEWHERE: &str = "sta_m45aa";
/// A lightsaber whose template only the Star Forge's own archives ship.
const STAR_FORGE_SABER: &str = "sta_temp_saber2";

/// A creature with no `appearance.2da` row keeps nothing. With a K1
/// install, dark side Bastila placed on the Star Forge from her kept facts
/// is drawn with the same models her own module draws her with, and keeps
/// her portrait on the Star Forge. A lightsaber that only the Star Forge
/// ships, kept in her hand, is drawn on the Temple Summit only when its
/// template is read from the Star Forge.
pub fn probes() -> Checks {
    vec![
        ("kept_needs_an_appearance", no_appearance()),
        ("kept_companion_drawn", drawn_elsewhere()),
        ("kept_companion_portrait", portrait_elsewhere()),
        ("kept_module_weapon_drawn", module_weapon_drawn()),
    ]
}

fn no_appearance() -> Result<String, String> {
    let kept = Kept::of(&ObjectData::unknown(TEMPLATE, [0.0; 3], 0.0));
    check(kept.is_none(), format!("{kept:?}"))
}

/// The facts the session reads off a creature's UTC that `Kept` uses: its
/// appearance and its worn items, each in the slot its struct id's bit
/// names.
fn facts(utc: &Gff) -> Result<ObjectData, String> {
    let appearance = utc
        .root
        .int("Appearance_Type")
        .and_then(|row| u16::try_from(row).ok())
        .ok_or("no Appearance_Type")?;
    let mut facts = ObjectData::unknown(TEMPLATE, [0.0; 3], 0.0);
    facts.body = Some(Body {
        appearance,
        size: 0,
        movement: 0,
        walk_mps: 0.0,
        run_mps: 0.0,
        head_arc_h: 0.0,
        bag: 0,
        destroy_ms: 0,
        fade_ms: None,
        bulk: None,
    });
    facts.inventory = utc
        .root
        .list("Equip_ItemList")
        .iter()
        .filter_map(|item| {
            Some(Held {
                template: item.resref("EquippedRes")?,
                stack: 1,
                slot: Some(item.id.trailing_zeros() as u8),
                droppable: false,
                infinite: false,
            })
        })
        .collect();
    Ok(facts)
}

fn names(models: &[Placed]) -> Vec<String> {
    models.iter().map(|placed| placed.ir.name.clone()).collect()
}

/// What the party table keeps of dark side Bastila, read from her template
/// in her own module.
fn kept_bastila(own: &Resolver) -> Result<Kept, String> {
    let utc = own
        .read(TEMPLATE, fmt_odyssey::ResType::UTC)
        .and_then(|bytes| Gff::parse(&bytes).ok())
        .ok_or(format!("{OWN_MODULE} has no {TEMPLATE}"))?;
    Kept::of(&facts(&utc)?).ok_or("nothing kept".into())
}

fn drawn_elsewhere() -> Result<String, String> {
    let discovery = crate::discover();
    let game = vfs::Game::Kotor1;
    if discovery.get(game).is_none() {
        return Ok(not_installed(game));
    }
    let own = resolver(&discovery, game, Some(OWN_MODULE))?;
    let elsewhere = resolver(&discovery, game, Some(ELSEWHERE))?;
    let kept = kept_bastila(&own)?;
    let at = ([0.0; 3], 0.0);
    let mut load = CreatureLoad::default();
    let lacks = !load.has(&elsewhere, TEMPLATE);
    let mut kept_models = Vec::new();
    let kept_view = load.place_kept(
        (&elsewhere, game),
        (1, TEMPLATE, &kept),
        [None; 4],
        at,
        &mut kept_models,
    )?;
    let mut own_models = Vec::new();
    let own_view =
        CreatureLoad::default().place((&own, game), (1, TEMPLATE), at, &mut own_models)?;
    let (kept_names, own_names) = (names(&kept_models), names(&own_models));
    check(
        lacks
            && kept_view.is_some()
            && own_view.is_some()
            && !kept_names.is_empty()
            && kept_names == own_names,
        format!(
            "{ELSEWHERE} lacks the template {lacks}, kept {kept:?} draws {kept_names:?}, \
             {OWN_MODULE} draws {own_names:?}"
        ),
    )
}

/// Dark side Bastila on the Temple Summit, kept with the Star Forge's own
/// lightsaber in her right hand. The Temple Summit's archives lack that
/// lightsaber's template, so it is drawn only when the Star Forge's
/// archives are passed as the hand's owner.
fn module_weapon_drawn() -> Result<String, String> {
    let discovery = crate::discover();
    let game = vfs::Game::Kotor1;
    if discovery.get(game).is_none() {
        return Ok(not_installed(game));
    }
    let own = resolver(&discovery, game, Some(OWN_MODULE))?;
    let star_forge = resolver(&discovery, game, Some(ELSEWHERE))?;
    let uti = fmt_odyssey::ResType::UTI;
    let only_star_forge = own.read(STAR_FORGE_SABER, uti).is_none()
        && star_forge.read(STAR_FORGE_SABER, uti).is_some();
    let mut kept = kept_bastila(&own)?;
    kept.weapons = [Some(format!("{STAR_FORGE_SABER}@{ELSEWHERE}")), None];
    let weapons_drawn = |owner: Option<&Resolver>| {
        let mut load = CreatureLoad::default();
        load.place_kept(
            (&own, game),
            (1, TEMPLATE, &kept),
            [None, None, owner, None],
            ([0.0; 3], 0.0),
            &mut Vec::new(),
        )?;
        Ok::<_, String>(load.weapons)
    };
    let (with_owner, without_owner) = (weapons_drawn(Some(&star_forge))?, weapons_drawn(None)?);
    check(
        only_star_forge && with_owner == 1 && without_owner == 0,
        format!(
            "only {ELSEWHERE} ships {STAR_FORGE_SABER}: {only_star_forge}, weapons drawn \
             with its archives {with_owner}, without them {without_owner}"
        ),
    )
}

fn portrait_elsewhere() -> Result<String, String> {
    let discovery = crate::discover();
    let game = vfs::Game::Kotor1;
    if discovery.get(game).is_none() {
        return Ok(not_installed(game));
    }
    let mut assets = ui::assets::GuiAssets::open(&discovery, game)?;
    assets.enter_module(OWN_MODULE);
    let own_p0 = assets.portrait_of(TEMPLATE, 0);
    let own_p4 = assets.portrait_of(TEMPLATE, 4);
    assets.enter_module(ELSEWHERE);
    let else_p0 = assets.portrait_of(TEMPLATE, 0);
    let else_p4 = assets.portrait_of(TEMPLATE, 4);
    let has_texture = |name: Option<&String>| {
        name.is_some_and(|name| {
            assets
                .resolver()
                .find_any(
                    name,
                    &[fmt_odyssey::ResType::TPC, fmt_odyssey::ResType::TGA],
                )
                .is_some()
        })
    };
    check(
        own_p0.is_some()
            && else_p0 == own_p0
            && else_p4 == own_p4
            && has_texture(else_p0.as_ref())
            && has_texture(else_p4.as_ref()),
        format!(
            "{OWN_MODULE} portraits ({own_p0:?}, {own_p4:?}), \
             {ELSEWHERE} portraits ({else_p0:?}, {else_p4:?})"
        ),
    )
}
