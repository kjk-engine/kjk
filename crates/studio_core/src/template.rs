//! The templates a project brings: copies of the install's placeable and
//! creature templates (`.utp`, `.utc`), changed for one object.
//!
//! A placeable or a creature placed in an area is made from its template.
//! The area's GIT entry gives it a place and names the template; the games
//! read nothing else of it (`asset_odyssey::module`, `as_placed`). The
//! template says what the object does. It names the scripts the object runs
//! on each event (a placeable's `OnOpen`, `OnUsed`, a creature's
//! `ScriptHeartbeat`, …). It says whether a placeable can be used
//! (`Useable`) and holds items (`HasInventory`), and which items it starts
//! with (`ItemList`).
//!
//! So an object's scripts and its use are changed in a template of its
//! own. The first change copies the object's template into the project
//! under a new name (`kje1_metalbox001`), points the object's GIT entry at
//! the copy, and changes the copy. The project's mod folder is mounted
//! over the install through a profile, so play makes the object from the
//! copy.

use fmt_odyssey::ResType;
use fmt_odyssey::gff::{Gff, GffField, GffStruct, GffValue};

use crate::git::{Kind, RESREF_LEN};

/// The start of the names the editor gives its copies: a name no template
/// of the games has.
pub const PREFIX: &str = "kje";

/// A template the project holds.
#[derive(Debug, Clone, PartialEq)]
pub struct Template {
    /// `UTP` for a placeable, `UTC` for a creature.
    pub restype: ResType,
    /// The template it was copied from.
    pub from: String,
    pub gff: Gff,
}

/// A change to an object's template.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// An event's script: the label (`OnOpen`, `ScriptHeartbeat`) and the
    /// script's resref, empty for none.
    Script(String, String),
    /// A placeable's `Useable` or `HasInventory`.
    Flag(String, bool),
    /// An item it starts with, by its template's resref (`.uti`).
    AddItem(String),
    /// Removes the item at this place in `ItemList`.
    RemoveItem(usize),
    /// The object's tag, which scripts find it by.
    Tag(String),
    /// Where a door or a trigger leads (its GIT entry's `LinkedToModule`,
    /// `LinkedTo` and `LinkedToFlags`).
    Link(Link),
    /// The conversation the object speaks (`Conversation`); empty for none.
    Conversation(String),
    /// A creature's, a store's or an encounter's numbers, name or lists
    /// (`fields`).
    Field(crate::fields::FieldChange),
}

/// Where a door or a trigger leads: a module (`LinkedToModule`, empty for
/// nowhere) and the tag of the door or waypoint to arrive at (`LinkedTo`,
/// empty for the module's entry). kjk takes any door or trigger whose link
/// names a module for a way out: a door when it is used, a trigger when it
/// is walked into.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Link {
    pub module: String,
    pub to: String,
    /// The arrival is a door (`LinkedToFlags` 1), not a waypoint (2).
    pub to_door: bool,
}

impl Link {
    /// Whether it leads anywhere.
    pub fn leads(&self) -> bool {
        !self.module.is_empty()
    }
}

/// Where the GIT entry `item` leads. Returns an unlinked `Link` when
/// `LinkedToFlags == Some(0)`, matching KOTOR and TSL (finding 4).
pub fn link_of(item: &GffStruct) -> Link {
    if item.uint("LinkedToFlags") == Some(0) {
        return Link::default();
    }
    Link {
        module: item
            .resref("LinkedToModule")
            .map(|module| module.to_ascii_lowercase())
            .unwrap_or_else(String::new),
        to: item
            .bytes("LinkedTo")
            .map(crate::game_text)
            .unwrap_or_else(String::new),
        to_door: item.uint("LinkedToFlags") == Some(1),
    }
}

/// Sets where the GIT entry `item` leads. Sets `LinkedToFlags = 2` whenever
/// the link names a module with an empty arrival tag so doors to a module's
/// default entry actually transition (finding 4).
pub fn set_link(item: &mut GffStruct, link: &Link) -> Result<(), String> {
    if link.leads() && !crate::resource_name(&link.module) {
        return Err(format!("{:?} is not a valid module name", link.module));
    }
    if crate::game_bytes(&link.to).len() > TAG_LEN {
        return Err(format!("a tag has at most {TAG_LEN} characters"));
    }
    let flags = match (link.leads(), link.to.is_empty(), link.to_door) {
        (false, _, _) => 0,
        (true, true, _) => 2,
        (true, false, true) => 1,
        (true, false, false) => 2,
    };
    set(
        item,
        "LinkedToModule",
        GffValue::ResRef(link.module.to_ascii_lowercase().into_bytes()),
    );
    let to = if link.leads() {
        crate::game_bytes(&link.to)
    } else {
        Vec::new()
    };
    set(item, "LinkedTo", GffValue::String(to));
    set(item, "LinkedToFlags", GffValue::Byte(flags));
    Ok(())
}

/// The longest tag the games keep.
pub const TAG_LEN: usize = crate::git::TAG_LEN;

/// The flags a placeable's template may have changed.
pub const FLAGS: [&str; 2] = ["Useable", "HasInventory"];

/// The template type of a kind made from its template, which the editor
/// gives templates of its own; `None` for a kind read whole from its GIT
/// entry (`whole`). Doors use `.utd` templates for scripts and behaviour
/// (finding 28).
pub fn restype(kind: Kind) -> Option<ResType> {
    match kind {
        Kind::Placeable => Some(ResType::UTP),
        Kind::Creature => Some(ResType::UTC),
        Kind::Door => Some(ResType::UTD),
        Kind::Trigger => Some(ResType::UTT),
        Kind::Sound => Some(ResType::UTS),
        Kind::Encounter => Some(ResType::UTE),
        Kind::Store => Some(ResType::UTM),
        Kind::Waypoint => None,
    }
}

/// Whether the games read an object of `kind` whole from its GIT entry
/// without a separate template file (waypoints).
pub fn whole(kind: Kind) -> bool {
    restype(kind).is_none()
}

/// Whether an object's tag is written to its GIT entry (waypoints, doors,
/// and triggers; doors and triggers also write their tag to their template
/// per finding 29).
pub fn tag_in_entry(kind: Kind) -> bool {
    whole(kind) || matches!(kind, Kind::Door | Kind::Trigger)
}

/// Reads the `Type` field of a `.utt` trigger template (`0` = generic,
/// `1` = transition, `2` = trap; finding 29).
pub fn trigger_type(utt: &Gff) -> Option<i64> {
    utt.root.int("Type")
}

/// Sets the `Type` field of a `.utt` trigger template (finding 29).
pub fn set_trigger_type(utt: &mut Gff, kind: i32) {
    set(&mut utt.root, "Type", GffValue::Int(kind));
}

/// The template types the project's folder may hold, with their
/// extensions.
pub const TYPES: [(ResType, &str); 9] = [
    (ResType::UTP, "utp"),
    (ResType::UTC, "utc"),
    (ResType::UTD, "utd"),
    (ResType::UTT, "utt"),
    (ResType::UTS, "uts"),
    (ResType::UTE, "ute"),
    (ResType::UTM, "utm"),
    // The project's own items (`items`) and its journal (`journal`). No
    // object of the area is made from these, so they stay whether or not
    // an object names them (`of_objects`).
    (ResType::UTI, "uti"),
    (ResType::JRL, "jrl"),
];

/// Whether templates of `restype` are the ones an object of the area is
/// made from. A project drops such a template once no object uses it. Its
/// items and its journal are kept until they are taken out by name.
pub fn of_objects(restype: ResType) -> bool {
    !matches!(restype, ResType::UTI | ResType::JRL)
}

/// The extension a template is written with.
pub fn extension(restype: ResType) -> &'static str {
    TYPES
        .iter()
        .find(|(of, _)| *of == restype)
        .map_or("utp", |(_, extension)| extension)
}

/// Whether `label` names an event's script: a placeable's `On…` field or a
/// creature's `Script…` field.
pub fn is_script(label: &str) -> bool {
    label.starts_with("On") || label.starts_with("Script")
}

/// The event scripts a template names: every resref field labelled as one
/// (`is_script`), in the template's order, empty ones too. The games'
/// templates hold all their events, empty or not.
pub fn scripts(gff: &Gff) -> Vec<(String, String)> {
    gff.root
        .fields
        .iter()
        .filter_map(|field| {
            let label = String::from_utf8_lossy(&field.label).into_owned();
            match &field.value {
                GffValue::ResRef(resref) if is_script(&label) => {
                    Some((label, String::from_utf8_lossy(resref).to_ascii_lowercase()))
                }
                _ => None,
            }
        })
        .collect()
}

/// A flag of the template; `None` where it has no such field.
pub fn flag(gff: &Gff, label: &str) -> Option<bool> {
    gff.root.uint(label).map(|value| value != 0)
}

/// The items a template starts with (`ItemList`'s `InventoryRes`).
pub fn items(gff: &Gff) -> Vec<String> {
    gff.root
        .list("ItemList")
        .iter()
        .map(|item| {
            item.resref("InventoryRes")
                .unwrap_or_else(String::new)
                .to_ascii_lowercase()
        })
        .collect()
}

fn set(item: &mut GffStruct, label: &str, value: GffValue) {
    match item
        .fields
        .iter_mut()
        .rev()
        .find(|field| field.label == label.as_bytes())
    {
        Some(field) => field.value = value,
        None => item.fields.push(GffField {
            label: label.as_bytes().to_vec(),
            value,
        }),
    }
}

fn item_list(gff: &mut Gff) -> &mut Vec<GffStruct> {
    let at = match gff
        .root
        .fields
        .iter()
        .position(|field| field.label == b"ItemList")
    {
        Some(at) => at,
        None => {
            gff.root.fields.push(GffField {
                label: b"ItemList".to_vec(),
                value: GffValue::List(Vec::new()),
            });
            gff.root.fields.len() - 1
        }
    };
    let field = &mut gff.root.fields[at];
    if !matches!(field.value, GffValue::List(_)) {
        field.value = GffValue::List(Vec::new());
    }
    match &mut field.value {
        GffValue::List(items) => items,
        _ => unreachable!("set to a list above"),
    }
}

/// Whether templates of `restype` hold items (`ItemList`): a placeable's,
/// a creature's carried items, a store's stock.
pub fn holds_items(restype: ResType) -> bool {
    matches!(restype, ResType::UTP | ResType::UTC | ResType::UTM)
}

/// Makes `change` in `gff`, a template of `restype`.
pub fn apply(gff: &mut Gff, restype: ResType, change: &Change) -> Result<(), String> {
    match change {
        Change::Script(label, script) => {
            known_event(&gff.root, label)?;
            if !script.is_empty() && !crate::resource_name(script) {
                return Err(format!("{script:?} is not a valid script name"));
            }
            set(
                &mut gff.root,
                label,
                GffValue::ResRef(script.to_ascii_lowercase().into_bytes()),
            );
        }
        Change::Flag(label, on) => {
            if restype != ResType::UTP || !FLAGS.contains(&label.as_str()) {
                return Err(format!(
                    "{label}: only a placeable's Useable and HasInventory are changed here"
                ));
            }
            set(&mut gff.root, label, GffValue::Byte(u8::from(*on)));
        }
        Change::AddItem(item) => {
            if !holds_items(restype) {
                return Err(
                    "only a placeable's, a creature's or a store's items are changed here".into(),
                );
            }
            if !crate::resource_name(item) {
                return Err(format!("{item:?} is not an item template's name"));
            }
            let list = item_list(gff);
            let at = list.len();
            list.push(GffStruct {
                id: at as u32,
                fields: vec![
                    GffField {
                        label: b"InventoryRes".to_vec(),
                        value: GffValue::ResRef(item.to_ascii_lowercase().into_bytes()),
                    },
                    GffField {
                        label: b"Repos_PosX".to_vec(),
                        value: GffValue::Word(at as u16),
                    },
                    GffField {
                        label: b"Repos_Posy".to_vec(),
                        value: GffValue::Word(0),
                    },
                ],
            });
        }
        Change::Tag(tag) => set_tag(&mut gff.root, tag)?,
        Change::Conversation(name) => set_conversation(&mut gff.root, name)?,
        Change::Field(change) => crate::fields::apply(gff, restype, change)?,
        Change::Link(_) => return Err("a link is the GIT entry's, not its template's".into()),
        Change::RemoveItem(at) => {
            let list = item_list(gff);
            if *at >= list.len() {
                return Err(format!("there is no item {at}"));
            }
            list.remove(*at);
            for (place, item) in list.iter_mut().enumerate() {
                item.id = place as u32;
                set(item, "Repos_PosX", GffValue::Word(place as u16));
            }
        }
    }
    Ok(())
}

/// The name of copy `n` of `from`: `kjeN_from`, cut to a resref's length.
/// The cut is made before a whole character. A name cut inside a letter
/// that takes more than one byte stopped the program.
pub fn series_name(n: u32, from: &str) -> String {
    let mut name = format!("{PREFIX}{n}_{from}");
    let mut end = name.len().min(RESREF_LEN);
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    name.truncate(end);
    name
}

/// A name for a copy of `from`: `kjeN_from`, cut to a resref's length
/// (`series_name`), for the smallest N from 1 that `taken` refuses.
pub fn fresh_name(from: &str, taken: impl Fn(&str) -> bool) -> String {
    (1..)
        .map(|n| series_name(n, from))
        .find(|name| !taken(name))
        .expect("some number is free")
}

fn set_conversation(item: &mut GffStruct, name: &str) -> Result<(), String> {
    if !name.is_empty() && !crate::resource_name(name) {
        return Err(format!("{name:?} is not a valid conversation name"));
    }
    set(
        item,
        "Conversation",
        GffValue::ResRef(name.to_ascii_lowercase().into_bytes()),
    );
    Ok(())
}

fn set_tag(item: &mut GffStruct, tag: &str) -> Result<(), String> {
    let bytes = crate::game_bytes(tag);
    if bytes.len() > TAG_LEN {
        return Err(format!("a tag has at most {TAG_LEN} characters"));
    }
    set(item, "Tag", GffValue::String(bytes));
    Ok(())
}

/// Makes `change` in a GIT entry, setting `OpenLockDiff = 4` alongside
/// `OpenLockDC` when `tsl` is true (finding 33).
pub fn apply_entry_for_game(
    item: &mut GffStruct,
    change: &Change,
    tsl: bool,
) -> Result<(), String> {
    match change {
        Change::Script(label, script) => {
            known_event(item, label)?;
            if !script.is_empty() && !crate::resource_name(script) {
                return Err(format!("{script:?} is not a valid script name"));
            }
            set(
                item,
                label,
                GffValue::ResRef(script.to_ascii_lowercase().into_bytes()),
            );
            Ok(())
        }
        Change::Tag(tag) => set_tag(item, tag),
        Change::Link(link) => set_link(item, link),
        Change::Conversation(name) => set_conversation(item, name),
        Change::Field(change) => crate::fields::apply_door_for_game(item, change, tsl),
        _ => Err("only a template has use, items and lists".into()),
    }
}

/// Makes `change` in a GIT entry read whole (`whole`): its tag or an
/// event's script. Flags and items belong to placeables' templates.
pub fn apply_entry(item: &mut GffStruct, change: &Change) -> Result<(), String> {
    apply_entry_for_game(item, change, false)
}

/// The event scripts a GIT entry read whole names (`scripts`).
pub fn entry_scripts(item: &GffStruct) -> Vec<(String, String)> {
    scripts(&Gff {
        file_type: *b"GIT ",
        root: item.clone(),
    })
}

/// Refuses an event the template or entry does not name. The games read
/// each kind's events by their own labels (a K1 trigger's `ScriptOnEnter`,
/// a placeable's `OnOpen`), and their templates hold every one, empty or
/// not: a label they lack is one the games never read.
fn known_event(item: &GffStruct, label: &str) -> Result<(), String> {
    let named = item
        .fields
        .iter()
        .any(|field| field.label == label.as_bytes() && matches!(field.value, GffValue::ResRef(_)));
    if !is_script(label) || !named {
        return Err(format!("{label} is not one of this object's events"));
    }
    Ok(())
}
