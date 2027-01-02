//! Who each seat's player is at a session's start (`sim::persona`): the
//! character made in character creation for the first seat, else the
//! default the host gives each seat. The player portraits and the body each
//! gives a class are `session::portraits`.

use session::portraits::Portraits;
use sim::creation::Creation;
use sim::levels::Choices;
use sim::{Level, Seat, SimWorld};
use ui::intent::CharacterDesc;
use vfs::resolver::Resolver;

/// What `made` asks the sim to make of `seat`'s player.
pub fn creation(portraits: &Portraits, seat: Seat, made: &CharacterDesc) -> Option<Creation> {
    Some(Creation {
        persona: portraits.persona(seat, &made.portrait, made.class, &made.name)?,
        abilities: made.abilities,
        choices: Choices {
            class: made.class,
            ability: None,
            skills: made.skills,
            feats: made.feats.clone(),
            powers: Vec::new(),
        },
    })
}

/// The character the first seat plays as, when one was made.
#[derive(Debug, Clone, Copy)]
pub enum Made<'a> {
    /// Character creation's.
    Desc(&'a CharacterDesc),
    /// Quick creation's by hand (`kjk play --made`): a class
    /// (`classes.2da` row), a player portrait, a name; the class's
    /// recommended scores and skills. An empty portrait means the first
    /// seat's default portrait, which a Classic run's starting soldier
    /// wears.
    Quick {
        class: u8,
        portrait: &'a str,
        name: &'a str,
    },
    /// No character was made. The first seat plays `kjk play`'s test
    /// character instead (`kit`). The character keeps the sheet that
    /// `--class` names.
    Kit,
}

/// The test character's face in each game, KOTOR 1's first. It is the
/// player portrait with long swept-back hair. Both games keep it in row 26
/// of `portraits.2da`, under a different name in each.
const KIT_FACE: [&str; 2] = ["po_pmhc4", "po_pmhc04"];

/// The test character's robe in each game, KOTOR 1's first. In KOTOR 2 it
/// is the "Jedi Robe". KOTOR 1 is lent none of KOTOR 2's items or bodies
/// (`vfs::lent`), so in KOTOR 1 the character wears KOTOR 1's own "Jedi
/// Robe".
const KIT_ROBE: [&str; 2] = ["g_a_jedirobe01", "a_robe_08"];

/// The "Blaster Pistol" in the test character's second weapon set in each
/// game, KOTOR 1's first. It is named here rather than found by its
/// `baseitems.2da` row, because KOTOR 2's first template of that row is an
/// empty placeholder ("Blaster Pistol: Null").
const KIT_PISTOL: [&str; 2] = ["g_w_blstrpstl001", "w_blaste_01"];

/// The first seat made `kjk play`'s test character. The character has the
/// face with long swept-back hair (`KIT_FACE`) on a soldier's body, unless
/// `face` is false because a body was asked for by hand (`--body`). The
/// character wears a Jedi robe (`KIT_ROBE`) and holds a lightsaber in its
/// right hand, with nothing in its left. A blaster pistol waits in its
/// second weapon set. Anything that cannot be given is told in a note, and
/// the start goes on without it.
fn kit(world: &mut SimWorld, portraits: &Portraits, face: bool) -> Vec<String> {
    use sim::inventory::slots::{BODY, RIGHT_WEAPON, RIGHT_WEAPON_2};
    let game = usize::from(world.level().game() == sim::combat::passive::Game::Tsl);
    let mut notes = Vec::new();
    if face {
        let class = session::portraits::DEFAULT_CLASS;
        match portraits.persona(Seat(0), KIT_FACE[game], class, "") {
            Some(persona) => {
                notes.push(format!(
                    "seat 0: the test character (appearance {})",
                    persona.appearance
                ));
                world.set_persona(persona);
            }
            None => notes.push(format!(
                "{}: not a player portrait here, so the test character keeps the default face",
                KIT_FACE[game]
            )),
        }
    }
    let worn = [
        (KIT_ROBE[game], BODY),
        (crate::arena::SABER, RIGHT_WEAPON),
        (KIT_PISTOL[game], RIGHT_WEAPON_2),
    ];
    if let Err(why) = world.wear_new_items(Seat(0), &worn) {
        notes.push(format!("the test character's robe and weapons: {why}"));
    }
    notes
}

/// Quick creation of `class`: its recommended scores, and the skills the
/// game picks for its first level (`Classes::auto`).
fn quick(
    level: &Level,
    resolver: &Resolver,
    (class, portrait, name): (u8, &str, &str),
) -> Result<CharacterDesc, String> {
    let table = resolver
        .two_da("classes")
        .ok_or("classes.2da: not found or unreadable")?;
    let row = usize::from(class);
    let abilities = session::classes::recommended(&table, row);
    // A level without classes (the course) takes the persona only.
    let skills = classes(level)
        .and_then(|classes| {
            let unmade = sim::creation::unmade_of(classes, class, abilities, 0);
            classes.auto(&unmade, &Vec::new(), class, 0)
        })
        .map_or([0; 8], |picks| picks.skills);
    Ok(CharacterDesc {
        class,
        female: false,
        portrait: portrait.to_string(),
        abilities,
        skills,
        name: name.to_string(),
        feats: Vec::new(),
        id: None,
    })
}

/// Every seat of `world` given its persona (the defaults; a seat drawn as a
/// body of `bodies`, the seats' in turn, a portrait of that body's sex, so
/// its portrait and voice match), and seat 0 the character `made`, when one
/// was: what was done, a line each.
pub fn start(
    world: &mut SimWorld,
    resolver: &Resolver,
    seats: u8,
    bodies: &[(String, String)],
    made: Option<Made>,
) -> Result<Vec<String>, String> {
    let portraits = Portraits::read(&crate::modules::ResolverSource(resolver))
        .ok_or("portraits.2da: not read")?;
    let appearances = resolver.two_da("appearance");
    let mut notes = Vec::new();
    let mut first_portrait = None;
    for seat in (0..seats.max(1)).map(Seat) {
        let female = bodies
            .get(usize::from(seat.0))
            .zip(appearances.as_ref())
            .and_then(|((body, _), table)| portraits.female_body(table, body));
        if let Some(persona) = portraits.default(seat, female) {
            notes.push(format!(
                "seat {}: appearance {}",
                seat.0, persona.appearance
            ));
            if seat == Seat(0) {
                first_portrait = portraits.at(persona.portrait);
            }
            world.set_persona(persona);
        }
    }
    let quickly;
    let made = match made {
        Some(Made::Desc(made)) => Some(made),
        Some(Made::Quick {
            class,
            portrait,
            name,
        }) => {
            // An empty portrait keeps the first seat's default portrait.
            let portrait = match (portrait, first_portrait) {
                ("", Some(default)) => default.texture.as_str(),
                _ => portrait,
            };
            quickly = quick(world.level(), resolver, (class, portrait, name))?;
            Some(&quickly)
        }
        Some(Made::Kit) => {
            notes.extend(kit(world, &portraits, bodies.is_empty()));
            None
        }
        None => None,
    };
    if let Some(made) = made {
        let creation = creation(&portraits, Seat(0), made)
            .ok_or(format!("portrait {}: not a player's", made.portrait))?;
        notes.push(format!(
            "seat 0 made: {} (class {}, appearance {})",
            made.name, made.class, creation.persona.appearance
        ));
        if classes(world.level()).is_some() {
            world.create(&creation)?;
        } else {
            notes.push("no classes here: the made character's sheet is not applied".into());
            world.set_persona(creation.persona);
        }
    }
    Ok(notes)
}

/// What a guest in `seat` asks the host to make of its character (`kjk join
/// --made`): quick creation's class, player portrait and name.
pub fn guest(
    level: &Level,
    resolver: &Resolver,
    seat: Seat,
    made: (u8, &str, &str),
) -> Result<Creation, String> {
    guest_made(level, resolver, seat, &quick(level, resolver, made)?)
}

/// The same for a character that the player `made` in character creation.
pub fn guest_made(
    level: &Level,
    resolver: &Resolver,
    seat: Seat,
    made: &CharacterDesc,
) -> Result<Creation, String> {
    if classes(level).is_none() {
        return Err("the host's area has no classes, so no character can be made in it".into());
    }
    let portraits = Portraits::read(&crate::modules::ResolverSource(resolver))
        .ok_or("portraits.2da: not read")?;
    creation(&portraits, seat, made).ok_or(format!("portrait {}: not a player's", made.portrait))
}

/// Seat 0's character of a loaded `world` made again as `made`, wearing
/// `gear` (`SimWorld::remake`).
pub fn remake(
    world: &mut SimWorld,
    resolver: &Resolver,
    made: &CharacterDesc,
    gear: &[(&str, u8)],
) -> Result<(), String> {
    let portraits = Portraits::read(&crate::modules::ResolverSource(resolver))
        .ok_or("portraits.2da: not read")?;
    let creation = creation(&portraits, Seat(0), made)
        .ok_or(format!("portrait {}: not a player's", made.portrait))?;
    world.remake(&creation, gear)
}

/// The classes `level` has, if any.
fn classes(level: &Level) -> Option<&sim::levels::Classes> {
    let classes = level.scripts()?.classes();
    (!classes.classes.is_empty()).then_some(classes)
}

/// The body `appearance` wearing `armour` is drawn with (`appearance.2da`,
/// as a creature's: the armour's body variation and texture), and the
/// model of `headgear` (an item) on its head, dressed for `aligned`
/// (`creature::align`). A module's own armour or headgear is read from
/// its owner in `owners` (`viewer::Owners`, `viewer::worn_model`).
pub fn wear(
    (resolver, (armour_owner, owner)): (&Resolver, crate::viewer::Owners<'_>),
    tables: &mut asset_odyssey::tables::Tables,
    (appearance, armour, headgear, aligned): crate::headgear::SeatLook,
) -> Option<crate::play::Wear> {
    use asset_odyssey::creature;
    let source = crate::viewer::ResolverSource(resolver);
    let dressed = crate::viewer::OwnItems {
        scene: &source,
        owner: armour_owner.map(crate::viewer::ResolverSource),
    };
    let mut base_tables = asset_odyssey::tables::Tables::default();
    let (mut look, used_base) = match creature::resolve_appearance(
        &dressed,
        u32::from(appearance),
        armour.clone(),
        tables,
    ) {
        Ok(look) => (look, false),
        Err(
            refusal @ (creature::CreatureRefusal::BadAppearanceTable(_)
            | creature::CreatureRefusal::NoAppearanceTable),
        ) if resolver.has_mod_copy("appearance", fmt_odyssey::ResType::TWO_DA) => {
            let base = crate::viewer::BaseAppearanceSource(crate::viewer::ResolverSource(resolver));
            let base_dressed = crate::viewer::OwnItems {
                scene: &base,
                owner: armour_owner.map(crate::viewer::ResolverSource),
            };
            let look = creature::resolve_appearance(
                &base_dressed,
                u32::from(appearance),
                armour,
                &mut base_tables,
            )
            .ok()?;
            bevy::log::warn!(
                "modded appearance.2da did not load ({refusal:?}); falling back to base appearance.2da for player look"
            );
            (look, true)
        }
        Err(_) => return None,
    };
    let (strides, head_arc_v) = if used_base {
        let base = crate::viewer::BaseAppearanceSource(crate::viewer::ResolverSource(resolver));
        creature::align(&base, &mut look, aligned, &mut base_tables);
        (
            creature::strides(&base, u32::from(appearance), &mut base_tables),
            creature::head_arc_v(&base, u32::from(appearance), &mut base_tables),
        )
    } else {
        if let Some(err) =
            crate::viewer::fill_fallback_head(resolver, tables, &mut base_tables, &mut look)
        {
            bevy::log::warn!(
                "modded heads.2da did not load ({err}); falling back to base heads.2da for player look"
            );
        }
        creature::align(&source, &mut look, aligned, tables);
        (
            creature::strides(&source, u32::from(appearance), tables),
            creature::head_arc_v(&source, u32::from(appearance), tables),
        )
    };
    Some(crate::play::Wear {
        body: look.body,
        head: look.head?,
        head_texture: look.head_texture,
        texture: look.body_texture,
        headgear: headgear
            .and_then(|item| crate::viewer::worn_model(owner, &source, tables, &item)),
        strides: strides.unwrap_or(crate::play::STRIDES),
        head_arc_v,
        envmap: look.envmap,
    })
}
