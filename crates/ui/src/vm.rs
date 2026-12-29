//! What screens show, filled by the game from the presented snapshot and
//! its settings. Screens read it and nothing else. A capture of play
//! (docs/UI-CATALOGUE.md, "UI catalogue") is a view model written as JSON.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Words kjk keeps in its code, such as a tag of the HUD's status icons.
/// The fields that hold them name this type rather than `&'static str`.
/// Serde's derive sees a `'static` lifetime in a field's type and then asks
/// that the JSON it reads lives for the whole run, which a file read at
/// run time does not. These fields are read with readers of their own
/// (`status_icons`, `answer_wait`).
pub type CodeWords = &'static str;

/// Character creation's class buttons, a table of the code. The type is
/// named for the same reason as `CodeWords`, although captures skip it.
pub type Offers = &'static [crate::screens::chargen::Offer];

/// A session starting: what the loading screen says.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionView {
    /// What is happening ("Connecting to …", "Loading …").
    pub status: String,
    /// The loading image (`load_<module>`), once the module is known.
    pub image: Option<String>,
    /// 0 to 1, when known.
    pub progress: Option<f32>,
    /// Why the last attempt failed, for the message box.
    pub error: Option<String>,
    /// The build ("kjk v0.1.0 (ab12cd34)"), in the main menu's corner.
    pub version: String,
    /// The game whose data the screens read (none: no screens).
    #[serde(with = "some_game")]
    pub campaign: Option<vfs::Game>,
}

/// An action a key does, and the key it is on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyRow {
    /// The settings' name (`forward`).
    pub action: String,
    pub label: String,
    /// The key's name (`KeyW`).
    pub key: String,
    /// A controller action.s other buttons beside `key`, its second and
    /// third (`key_mapping::MAX_BUTTONS`), in order: none where it has one.
    /// The settings keep them all in one, joined with commas
    /// (`pad.saber_style = DPadDown,RightThumb`).
    pub more: Vec<String>,
    /// A movement key (the key mapping's first filter), else the game's.
    pub movement: bool,
    /// The actions that may keep the same binding (their moments never
    /// meet, or a screen takes one of them): a rebinding swaps with any
    /// other on it.
    pub shares: Vec<String>,
    /// Its "Guns" bindings as the settings keep them: None where it
    /// has none, else the bindings it has besides `key` with a gun, joined
    /// with commas (`key_mapping::PAD_GUN_PREFIX`, `GUN_SEPARATOR`).
    pub gun: Option<String>,
    /// The bindings it acts on with a gun where those are others than
    /// `key`, joined with commas, its own first where it keeps it: empty
    /// where another's "Guns" binding takes its binding (that wins).
    /// None where it acts on `key` alone with a gun too.
    pub gun_key: Option<String>,
    /// A row `key_mapping::gun_rows` adds for an action's second or more
    /// binding with a gun, which the lists do not show.
    #[serde(skip)]
    pub also: bool,
    /// Its label is the combat mode's own (`PadSet::names`), shown everywhere
    /// as it is.
    pub renamed: bool,
}

/// An item in an open container: a stack of what is alike (as KOTOR's
/// containers merge them), by the container's slots it holds and how many
/// items it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LootRow {
    /// The items of the stack (script object ids), and how many each is.
    pub items: Vec<u32>,
    pub stacks: Vec<u16>,
    pub count: u32,
    pub name: Vec<u8>,
    pub icon: Option<String>,
    /// Asked for, not yet confirmed by the host.
    pub pending: bool,
}

/// The container this player holds open, as the snapshot has it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LootView {
    /// Its index among the module's objects.
    pub container: u32,
    pub title: Vec<u8>,
    /// What is left in it.
    pub rows: Vec<LootRow>,
    /// What the party may put in it (its give mode, `screens::container`):
    /// what it carries but its plot items, stacked alike.
    pub give: Vec<LootRow>,
}

/// What an item is, as the inventory's and the store's filters sort it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemKind {
    Datapad,
    Weapon,
    /// Worn anywhere but the hands.
    Armour,
    /// Used from the inventory (a medpac, a grenade, a mine).
    Useable,
    /// A plot item.
    Quest,
    #[default]
    Misc,
}

/// A thing listed by name and icon (a skill, a power, an item), with a
/// count or rank where it has one, and its description; an item its kind.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    pub name: Vec<u8>,
    pub icon: Option<String>,
    pub count: Option<u32>,
    pub description: Vec<u8>,
    pub kind: Option<ItemKind>,
}

/// A quest in the journal: its name, the text of the entry it has reached
/// (after its planet's name, as KOTOR 2 writes it), whether that entry ends
/// it (a completed quest), and its planet (`planetary.2da` row, -1 for
/// none).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuestView {
    pub name: Vec<u8>,
    pub description: Vec<u8>,
    pub done: bool,
    pub planet: i32,
}

/// A party member (the player's own character, or one the bar brings up),
/// as the in-game screens show it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CharacterView {
    /// Its object id: whom the equip page dresses.
    pub id: u32,
    /// The setting that hides what it wears on its head (the equip page's
    /// eye); none for a character the choice cannot be kept for.
    pub headgear_setting: Option<String>,
    /// The setting its own Movie Duels stance is kept in (the character
    /// page's Stance). None for a character the choice cannot be kept for,
    /// or that this player may not pick a stance for.
    pub stance_setting: Option<String>,
    /// The name of the stance set it stands in, or the one it waits for;
    /// none while it stands in no set.
    pub stance: Option<String>,
    /// The AI style a companion fights in while no player controls it
    /// (the scripts' `NPC_AISTYLE_*` number, the character page's AI
    /// Style). None for a player's own character, and for a companion this
    /// player may not set.
    pub ai_style: Option<u8>,
    /// Its class (`classes.2da` row) when its template says (a
    /// companion's); the level-up screen's class.
    pub class_row: Option<u8>,
    pub name: Vec<u8>,
    /// Its classes' names and its levels in each, in the order it took
    /// them (a Soldier who became a Jedi Guardian has both), when known.
    pub classes: Vec<(Vec<u8>, u8)>,
    pub portrait: Option<String>,
    pub level: u8,
    /// Current and most.
    pub hp: (i32, i32),
    pub fp: (i32, i32),
    pub defence: i32,
    /// Strength to charisma.
    pub abilities: [u8; 6],
    /// Its own ability scores and skill ranks, without what its items and
    /// effects add. A level is taken from these, so the level-up screen
    /// shows them and counts its skill points from them, as both games'
    /// level-up screens do.
    pub own_abilities: [u8; 6],
    pub own_skills: [u8; 8],
    /// Each skill's total, by `skills.2da` row, as both games' scripts read
    /// it (`GetSkillRank`). The total is the skill's own ranks plus what its
    /// items, effects and feats add and its key ability's modifier. KOTOR
    /// 2's skills page shows the ranks, the bonus (the total less the ranks)
    /// and this total.
    pub skill_totals: [i32; 8],
    /// Fortitude, reflex, will, with abilities.
    pub saves: [i32; 3],
    /// Good and evil, 0 (dark) to 100 (light); 50 is neutral.
    pub alignment: u8,
    /// Active alignment mastery summary for `LBL_FORCEMASTERY`, when earned.
    pub mastery: Option<String>,
    /// Right hand, left hand.
    pub weapons: [Option<Entry>; 2],
    /// Damage range ("3-8") and attack bonus, by hand. A hand that shows
    /// no weapon has an empty damage range and no attack bonus.
    pub damage: [String; 2],
    pub attack: [Option<i32>; 2],
    pub skills: Vec<Entry>,
    pub powers: Vec<Entry>,
    pub feats: Vec<Entry>,
    /// The party's XP, what the next level asks, and whether it may take
    /// it.
    pub xp: i32,
    pub next_xp: Option<i32>,
    pub may_level: bool,
    /// Its next level, while it may take one: the class it takes it in (its
    /// latest) and what it may pick.
    pub next_level: Option<(u8, PicksView)>,
    /// That level with the game's picks (`sim::levels::Classes::auto`): what
    /// Auto Level Up asks.
    pub auto_level: Option<AutoLevelView>,
    /// The skill points it left unspent at its levels before: its next
    /// level offers them with the level's own.
    pub unspent: u8,
    /// What the party carries: each item's id, how it shows, where it may
    /// be worn and whether this member may use it. The list is shared with
    /// the game, which keeps it from frame to frame, so a view made each
    /// frame does not copy the items.
    #[serde(with = "arc_slice")]
    pub owned: Arc<[Owned]>,
    /// What it wears, by `INVENTORY_SLOT_*`.
    pub worn: Vec<(u8, Owned)>,
    /// The slots its body has locked (`sim::inventory::slots::locked`'s
    /// mask: TSL's one-handed Kreia's off hands).
    pub locked: u32,
    /// It is a droid (`racialtypes.2da` row 5). The equip page then shows
    /// the droid's icons and names for its slots.
    pub droid: bool,
    /// The party's credits.
    pub credits: i32,
}

/// The game's picks for a level: its class, the ability raised, the skill
/// ranks added, the feats and powers (`classes.2da`, `feat.2da`, `spells.2da`
/// rows).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoLevelView {
    pub class: u8,
    pub ability: Option<u8>,
    pub skills: [u8; 8],
    pub feats: Vec<u16>,
    pub powers: Vec<u16>,
}

/// An item in play: its object id, how it shows, the `INVENTORY_SLOT_*`
/// bits it may be worn in, whether the member shown may use it on itself
/// (the inventory's Use Item) and may wear it; and, by weapon set, whether it may
/// not go in that set's off hand beside what its main hand holds (the
/// hands' pairing, `sim::inventory::pairs`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Owned {
    pub item: u32,
    pub entry: Entry,
    pub slots: u32,
    pub usable: bool,
    /// Not for the member shown's race (`baseitems.2da` `droidorhuman`):
    /// the equip page leaves it out, as both games' do.
    pub unfit: bool,
    /// Why the member shown may not wear it (a feat it lacks, a use limit
    /// it fails, `sim::script::State::equip_refusal`), as a line; `None`
    /// when it may. The equip page lists it in red, as both games' do, and
    /// tells the line in red over its description.
    pub refused: Option<Vec<u8>>,
    pub unpaired: [bool; 2],
    /// The member's numbers were it put on, a slot each it may go in among
    /// the hands and the body (the equip page's preview).
    pub previews: Vec<Preview>,
}

/// A member's numbers as the equip page shows them (`CharacterView`'s
/// `attack`, `damage`, `defence`), were an item put on in `slot`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preview {
    pub slot: u8,
    pub attack: [Option<i32>; 2],
    pub damage: [String; 2],
    pub defence: i32,
}

/// A 3D view a screen shows in a control, as KOTOR draws a model there.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SceneView {
    /// The campaign's main menu model, animated.
    MainMenu,
    /// The party's nth member (`ViewModel::party`), standing on the
    /// character sheet's stage, its backdrop as its alignment (0 dark to
    /// 100 light) poses it.
    Member { nth: usize, alignment: u8 },
    /// An item template's model (a weapon on the upgrade bench).
    Item(String),
    /// Character creation's class tile: the body player portrait `portrait`
    /// (its texture) gives `class` (a `classes.2da` row), in plain clothes,
    /// idling on KOTOR 2's class selection stage.
    Class { portrait: String, class: u8 },
    /// The character being made: the body player portrait `portrait` (its
    /// texture) gives `class`, in plain clothes, whole (`head` false) or its
    /// head close up (the portrait picker's).
    Made {
        portrait: String,
        class: u8,
        head: bool,
    },
    /// A model by name, looping its `default` clip (the galaxy map's
    /// planet, and its galaxy behind the planets).
    Model(String),
    /// A creature of `appearance.2da` row `appearance`, whole, dressed as
    /// the world dresses it by the item in its body slot, `armour` (an
    /// item template; none: nothing), and for its alignment, `good_evil`
    /// (none known: a new character's): the party selection's companion.
    Dressed {
        appearance: u16,
        armour: Option<String>,
        good_evil: Option<u8>,
    },
}

/// One running effect's icon on a portrait: its `effecticon.2da` row's
/// `iconresref` and whether the row is a good one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectIcon {
    pub icon: String,
    pub good: bool,
}

/// A party member as the menu bar and the HUD show it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MemberView {
    pub name: Vec<u8>,
    /// Its class's name, when known.
    pub class: Vec<u8>,
    pub level: u8,
    pub portrait: Option<String>,
    /// Current and most.
    pub hp: (i32, i32),
    pub fp: (i32, i32),
    /// The equip page dresses it: the player's own character, or for the
    /// host a companion no seat plays (I30 P14).
    pub dresses: bool,
    /// The party's XP lets it take a level, and this player gives it (as
    /// `dresses`): the mark over its portraits.
    pub may_level: bool,
    /// What the player playing it is in, its portrait's icon (R10).
    pub busy: Option<Busy>,
    /// The seat of another player who plays it, if one does: its HUD
    /// portrait names that player (`hud::players`).
    pub played_by: Option<u8>,
    /// Its running effects' icons, in the order they took hold, as
    /// KOTOR's portrait counts them (`effecticon.2da`'s `good`, an icon
    /// without one not counted): stacked on its portraits
    /// (`hud::effect_icons`).
    pub effects: Vec<EffectIcon>,
    /// Down, held or under a state (`sim::Fighter::debilitated`): its
    /// portrait's overlay, in its icons' place.
    pub debilitated: bool,
    /// A poison runs in it: its vitality bar drawn green.
    pub poisoned: bool,
    /// Its body (`sim::SimId`): what a click on its portrait or its icon
    /// names.
    pub id: u32,
}

/// What a player is in, as the HUD's portraits show it (R10; the sim's
/// `Busy`): talking, trading, at a pazaak table, asking the host in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Busy {
    Talking,
    Shopping,
    Pazaak,
    Asking,
}

/// The map page: the area's name, its picture and what lies on it, each
/// place fractions across the part of the picture the map uses and down it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapView {
    pub area: Vec<u8>,
    /// The area's picture (`lbl_map<area>`), where the area has a map and
    /// the install the picture.
    pub picture: Option<String>,
    /// The share of the picture's width the map uses (KOTOR 1's 440 of its
    /// 512 columns, KOTOR 2's all).
    pub used: f32,
    /// Where the player stands and how far its arrow turns from pointing
    /// up (radians, clockwise).
    pub player: Option<([f32; 2], f32)>,
    /// Where the rest of the party stands.
    pub party: Vec<[f32; 2]>,
    /// The notes shown (waypoints' `MapNote`s enabled), in the area's
    /// order.
    pub notes: Vec<MapNoteView>,
    /// What the party has explored of it, where the area keeps that.
    pub fog: Option<FogView>,
    /// The return button's label (a strref) as the scripts set it
    /// (`SetReturnStrref`); greyed without one.
    pub return_button: Option<u32>,
    /// Whether a script turned the return button off (`SetReturnStrref`'s
    /// `bShow` false).
    pub return_hidden: bool,
    /// The question its press asks before the party returns to the Ebon
    /// Hawk (a strref, `SetReturnStrref`'s), and why the return is refused
    /// now (a strref, `sim::Transit::refused`; 0 none): the button greyed,
    /// a press says why.
    pub return_query: u32,
    pub return_refused: u32,
}

/// What the party has explored of an area's map: its cells across and
/// down the part of the picture the map uses, row by row from the top
/// left, explored or not.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FogView {
    pub cells: [usize; 2],
    pub explored: Vec<bool>,
}

/// A note on the map: where, and its words.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MapNoteView {
    pub at: [f32; 2],
    pub text: Vec<u8>,
}

/// A class character creation offers (a `classes.2da` row).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClassView {
    pub name: Vec<u8>,
    pub hit_die: u8,
    /// Skill points a level, before intelligence.
    pub skill_points: u8,
    /// Its recommended scores, strength to charisma.
    pub abilities: [u8; 6],
    /// Its primary ability (`primaryabil`, 0 for strength to 5 for
    /// charisma): the score a level's Recommended raises.
    pub primary: u8,
    /// Level one's fortitude, reflex and will, before abilities.
    pub saves: [i32; 3],
    /// Which of the eight skills are its own.
    pub class_skills: [bool; 8],
    /// The skills it recommends, first first.
    pub skill_order: Vec<usize>,
    /// What its first level may pick.
    pub picks: PicksView,
}

/// TSL's workbench as its player sees it (`screens::workbench`): the bench,
/// whether upgrading may be chosen, the party's components (chemicals at
/// the lab station), what it may make and what it may break down.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkbenchView {
    pub bench: crate::intent::BenchDesc,
    pub upgrade: bool,
    pub stock: i32,
    pub recipes: Vec<RecipeView>,
    pub breakdowns: Vec<BreakdownView>,
}

/// An item the workbench may make: its table's row, the item, its tab
/// (the table's `group`: armour, ranged, melee, lightsaber, other), its
/// price, whether the maker's skill reaches it, the skill with both the
/// maker's rank and the required rank ("Repair: 5 / 12"), how many the party
/// carries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecipeView {
    pub row: u16,
    pub entry: Entry,
    pub group: u8,
    pub price: u32,
    pub open: bool,
    pub skill: Vec<u8>,
    pub held: u32,
}

/// An item the party carries that the workbench breaks down: its id, the
/// item, and what it yields.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BreakdownView {
    pub item: u32,
    pub entry: Entry,
    pub yields: u32,
}

/// A portrait a player character may have (a `portraits.2da` row).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortraitView {
    pub texture: String,
    pub female: bool,
}

/// What character creation chooses from.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChargenView {
    /// The class buttons (`screens::chargen::offer_of`).
    #[serde(skip)]
    pub offer: Offers,
    /// Every `classes.2da` row, by row (level-up shows any class).
    pub classes: Vec<ClassView>,
    /// "Male", "Female".
    pub genders: [Vec<u8>; 2],
    pub portraits: Vec<PortraitView>,
    /// The eight skills' descriptions (strrefs).
    pub skill_text: [u32; 8],
    /// Random's letter tables, when the install has them.
    #[serde(skip)]
    pub names: Option<NameTables>,
    /// The seed of creation's random draws: Random's names, and the
    /// portrait each class tile shows.
    pub seed: u64,
    /// A level's skill points are the class's and the INT modifier whole
    /// (TSL's), not half their sum (K1's): `sim::levels::Classes`.
    pub whole_skill_points: bool,
}

/// The letter tables random names come from (`humanm`, `humanf`,
/// `humanl`).
#[derive(Debug, Clone, PartialEq)]
pub struct NameTables {
    pub male: fmt_odyssey::ltr::Ltr,
    pub female: fmt_odyssey::ltr::Ltr,
    pub last: fmt_odyssey::ltr::Ltr,
}

/// An item in a trade: its object id, how it shows (its count none when
/// it never runs out), and its price for one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ware {
    pub item: u32,
    pub entry: Entry,
    pub price: i32,
}

/// A trade with a store (`OpenStore`): the store (its object id), what it
/// sells at its prices, what the party may sell it at what it pays, the
/// party's credits, and whether it sells and buys at all.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StoreView {
    pub store: u32,
    pub stock: Vec<Ware>,
    pub offers: Vec<Ware>,
    pub credits: i32,
    pub sells: bool,
    pub buys: bool,
}

/// What kind of item an upgrade bench takes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpgradeKind {
    #[default]
    Ranged,
    Lightsaber,
    Melee,
    Armour,
}

/// An item that takes upgrades (by object id), with its slots.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpgradeItem {
    pub id: u32,
    pub item: Entry,
    /// Its template (its model, in the bench's 3D view).
    pub template: String,
    pub kind: UpgradeKind,
    pub slots: Vec<UpgradeSlot>,
    /// The parts of its description, from which the bench writes it again
    /// with the visit's changes. Its requirements are the item's own,
    /// without those of the upgrades in its slots.
    pub text: ItemText,
    /// The headings of requirements in the order this game lists them
    /// (`assets::with_fitted_requirements`).
    pub headings: Vec<Vec<u8>>,
    /// The name of the party member who has it equipped, as the party
    /// screens show that member. It is `None` for an item that nobody has
    /// equipped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worn_by: Option<Vec<u8>>,
}

impl UpgradeItem {
    /// The item's name as the bench shows it. When a party member has the
    /// item equipped, the member's name follows in parentheses, as in
    /// "Lightsaber (Visas Marr)". This is kjk's own addition, which a player
    /// asked for. An empty name adds nothing.
    pub fn label(&self) -> Vec<u8> {
        let mut label = self.item.name.clone();
        let wearer = self.worn_by.as_deref().map(<[u8]>::trim_ascii);
        if let Some(wearer) = wearer.filter(|wearer| !wearer.is_empty()) {
            label.extend_from_slice(b" (");
            label.extend_from_slice(wearer);
            label.push(b')');
        }
        label
    }
}

/// An item's description in parts, as KOTOR 2's upgrade bench writes it
/// (the item's property description): what a character needs to use it,
/// the lines that say who may not use it, its stats, then its own text.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ItemText {
    /// What a character needs to use it, under a heading each. A line that
    /// comes with an `upgrade.2da` row counts only while that row's bit is
    /// in `fitted`.
    pub requirements: Vec<crate::assets::Requirements>,
    pub head: Vec<u8>,
    /// Its own stats. A stat that comes with an `upgrade.2da` row is in
    /// force only while that row's bit is in `fitted`.
    pub stats: Vec<crate::assets::Stat>,
    /// The `upgrade.2da` rows fitted, as bits (its template's and its own).
    pub fitted: u32,
    /// A weapon's critical threat, written after its first stat (its
    /// damage), with the Keen and Massive Criticals properties that change
    /// it. An edge that comes with an `upgrade.2da` row counts only while
    /// that row is in `fitted`.
    pub critical: Option<(crate::assets::Critical, Vec<crate::assets::Edge>)>,
    /// Its own text, or KOTOR's "No Description Set" when it has none.
    pub text: Vec<u8>,
}

impl ItemText {
    /// Its stats in force with the rows `fitted` (bits).
    pub fn stats_in_force(&self, fitted: u32) -> impl Iterator<Item = &[u8]> {
        let has = move |row: u8| crate::assets::fitted_row(fitted, row);
        self.stats
            .iter()
            .filter(move |stat| stat.upgrade.is_none_or(has))
            .map(|stat| stat.line.as_slice())
    }

    /// Its stats that come with the row `row` alone (KOTOR's keyed
    /// property string).
    pub fn stats_of_row(&self, row: u8) -> impl Iterator<Item = &[u8]> {
        self.stats
            .iter()
            .filter(move |stat| stat.upgrade == Some(row))
            .map(|stat| stat.line.as_slice())
    }

    /// The description with the rows `fitted` in force and `more` stat
    /// lines after its own: the requirements, the head, a line for each
    /// stat, an empty line after the stats, then its text. The critical
    /// threat counts the `added` edges of the upgrades fitted to it besides
    /// its own.
    pub fn written<'a>(
        &'a self,
        fitted: u32,
        more: impl Iterator<Item = &'a [u8]>,
        added: &[crate::assets::Edge],
    ) -> Vec<u8> {
        self.written_under(&self.requirements, fitted, more, added)
    }

    /// The same, with `requirements` listed in place of its own.
    pub fn written_under<'a>(
        &'a self,
        requirements: &[crate::assets::Requirements],
        fitted: u32,
        more: impl Iterator<Item = &'a [u8]>,
        added: &[crate::assets::Edge],
    ) -> Vec<u8> {
        let mut out: Vec<u8> = requirements
            .iter()
            .flat_map(|requirements| requirements.written(fitted))
            .collect();
        out.extend_from_slice(&self.head);
        let mut stats = 0;
        let critical = self.critical.as_ref().map(|(critical, edges)| {
            let own = edges.iter().filter(|edge| {
                edge.upgrade
                    .is_none_or(|row| crate::assets::fitted_row(fitted, row))
            });
            critical.line(own.chain(added))
        });
        for line in self.stats_in_force(fitted).chain(more) {
            out.extend_from_slice(line);
            out.push(b'\n');
            stats += 1;
            if stats == 1
                && let Some(critical) = &critical
            {
                out.extend_from_slice(critical);
                out.push(b'\n');
            }
        }
        if stats > 0 {
            out.push(b'\n');
        }
        out.extend_from_slice(&self.text);
        out
    }
}

/// An upgrade slot: what is in it (an upgrade fitted, with its
/// `upgrade.2da` row to take it out, TSL's its slot; a lightsaber's colour
/// crystal, which stays), what the party carries of its kind, and (TSL's)
/// the slot an upgrade chosen goes into while it is empty. Its name and
/// the picture an empty slot shows are the game's own for its kind of
/// upgrade.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpgradeSlot {
    pub fitted: Option<(Option<u8>, UpgradePart)>,
    pub choices: Vec<UpgradeChoice>,
    pub at: Option<u8>,
    pub name: Vec<u8>,
    pub icon: Option<String>,
    /// While it is empty, the `upgrade.2da` row of the item's own stats
    /// that an upgrade put in would bring (KOTOR 1's keyed stats).
    pub keyed: Option<u8>,
}

/// An upgrade as the bench shows it. Its entry's description is the
/// upgrade's whole description (its stats, then its text). `stats` are its
/// own stat lines alone. `row` is its `upgrade.2da` row where fitting it
/// sets a bit of the item (KOTOR 1's upgrades); TSL's upgrades add their
/// own stats instead.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpgradePart {
    pub entry: Entry,
    pub stats: Vec<Vec<u8>>,
    /// Its Keen and Massive Criticals properties, which change the critical
    /// threat of the weapon it is fitted to.
    pub edges: Vec<crate::assets::Edge>,
    pub row: Option<u8>,
    /// What a character needs to use the item it is fitted to, besides the
    /// item's own requirements (KOTOR 2's upgrade items).
    pub requirements: Vec<crate::assets::Requirements>,
}

/// An upgrade the party carries that a slot lists: its object id, how it
/// shows, and whether the item takes it (TSL's bench lists one of an
/// upgrade level above the item's, greyed).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UpgradeChoice {
    pub id: u32,
    /// Shared by every slot that lists the upgrade.
    #[serde(with = "arc_value")]
    pub part: Arc<UpgradePart>,
    pub fits: bool,
}

/// A level to take (`ShowLevelUpGUI`): who takes it (its object id), the
/// class (a `classes.2da` row) and the level reached.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelUpView {
    pub who: u32,
    pub class: u8,
    pub level: u8,
    /// Ability scores and skill ranks now, the character's own
    /// (`CharacterView::own_abilities`).
    pub abilities: [u8; 6],
    pub skills: [u8; 8],
    /// The skill points left unspent at its levels before, added to the
    /// level's own.
    pub unspent: u8,
    /// The feats and powers it may pick.
    pub picks: PicksView,
}

/// What a level may pick: the feats and powers it may (by `feat.2da` and
/// `spells.2da` row, recommended first, as the pages show them) and how
/// many of each.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PicksView {
    pub feats: Vec<(u16, Entry)>,
    pub feat_count: u8,
    pub powers: Vec<(u16, Entry)>,
    pub power_count: u8,
    /// The feat chart, a chain a row (`sim::levels::Classes::chart`).
    pub chart: Vec<[Option<(u16, Entry)>; 3]>,
    /// The chart's feats the character has (or the level grants).
    pub known: Vec<u16>,
    /// The power chart, drawn as the feat chart
    /// (`sim::levels::Classes::power_chart`).
    pub power_chart: Vec<[Option<(u16, Entry)>; 3]>,
    /// The powers the character has.
    pub known_powers: Vec<u16>,
    /// The level's class skills: the class's own and those the
    /// character's Class Skill feats make (`sim::levels::class_skills`).
    pub class_skills: [bool; 8],
    /// The feats in `feats` that need another feat picked at this same
    /// level first, each with the feats it needs.
    pub feat_needs: Vec<(u16, Vec<u16>)>,
    /// The powers in `powers` that need another power picked at this same
    /// level first, each with the powers it needs.
    pub power_needs: Vec<(u16, Vec<u16>)>,
}

/// A binding as a prompt shows it: its words (`F`, `Mouse 4`), and while a
/// pad plays, its buttons drawn (`icons`) in their place.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeyLabel {
    pub words: Vec<u8>,
    pub badge: Option<String>,
}

/// One thing the power wheel offers, or one item in its arc.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WheelEntry {
    /// The icon of the power, the item or the mode.
    pub icon: String,
    /// The name the centre label shows while the entry is highlighted.
    pub name: Vec<u8>,
    /// How many the character has left. Only an item has a count.
    pub count: Option<u32>,
    /// The character cannot use the entry now, or cannot pay for it.
    pub dim: bool,
    /// The entry is on: the feat attack the weapon in hand uses, or stealth
    /// mode while the character is in stealth.
    pub lit: bool,
    /// What the game says of the entry: a power's or a feat's description
    /// from its table, or the description of the item the kind uses now.
    /// Stealth mode and mines have none. Only the action bar setup screen
    /// shows it.
    pub description: Vec<u8>,
    /// The wheel's group of the entry, as `sim::combat::bar::Group` counts
    /// them. The wheel leaves a small gap where the group changes.
    pub group: u8,
    /// For a kind of item, how many different items of that kind the
    /// character carries. The wheel stacks frames behind an entry with two
    /// or more.
    pub kinds: u8,
}

/// The power wheel, drawn while the player holds its key
/// (`screens::wheel`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WheelView {
    /// Everything the wheel offers, in its order.
    pub entries: Vec<WheelEntry>,
    /// The entry shown in the ring's top slot. The ring shows at most 28
    /// entries (`screens::wheel::RING_SHOWN`) from this one on, and wraps
    /// round to the start of the list.
    pub first: usize,
    /// The highlighted entry, by its place in `entries`.
    pub at: Option<usize>,
    /// The items of the highlighted kind, when the character carries two
    /// or more different items of that kind.
    pub arc: Vec<WheelEntry>,
    /// The arc item that letting go uses, by its place in `arc`.
    pub arc_at: Option<usize>,
    /// Where the player points, in H from the wheel's centre with y up.
    /// The wheel draws a small dot there.
    pub pointer: [f32; 2],
    /// The stick selects arc items relative to where it entered the arc.
    pub stick_in_arc: bool,
    /// While a controller plays, the buttons of Previous power and Next
    /// power, which turn the ring back and on, drawn as that controller's
    /// buttons (empty for one with none).
    pub bumpers: Option<[String; 2]>,
    /// Whether each of `bumpers` is held, not clicked: the wheel says
    /// "Hold" under it.
    pub bumpers_held: [bool; 2],
}

/// An action bar slot as the HUD draws it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarSlot {
    /// The icon of what the slot holds. An empty slot has none, and the HUD
    /// draws only its frame and its key.
    pub icon: Option<String>,
    /// How many of the slot's chosen item the character has left. Only a
    /// slot that holds a kind of item has a count.
    pub count: Option<u32>,
    /// The key or the controller's buttons that use the slot.
    pub key: KeyLabel,
    /// The character cannot use what the slot holds now.
    pub dim: bool,
    /// The slot's key is held, or what the slot holds is on. Stealth mode is
    /// on while the character is in stealth, and a feat attack is on while
    /// the weapon in hand uses it.
    pub lit: bool,
    /// For a slot that holds a kind of item, how many different items of
    /// that kind the character carries. With two or more, frames are drawn
    /// stacked behind the slot, as the power wheel stacks them behind its
    /// entry.
    pub kinds: u8,
    /// The key or the controller's buttons that fire what the slot holds,
    /// drawn at the slot's bottom. Only the feat slot has one, and only
    /// while a blaster is in hand: the slot's own key (at its top) moves on
    /// to the next feat attack, and this one fires the feat attack shown.
    pub fire: Option<KeyLabel>,
    /// While a controller plays, no binding of the controller's reaches
    /// the slot (`game::pad::PadMap::reaches`): the HUD and the action bar
    /// setup page leave it out, and keep what it holds.
    pub unreached: bool,
}

/// The action bar setup screen (`screens::action_bar::ActionBar`): the bar of
/// one party member and everything that member can put on it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarSetupView {
    /// The party member whose bar the screen shows.
    pub who: u32,
    /// The bar's slots, always ten, each with its key or its controller
    /// buttons.
    pub slots: Vec<BarSlot>,
    /// Each slot's keyboard key or mouse button, named as `UiInput::raw`
    /// names a press of it (`Digit1`, `MouseBack`). A slot whose key is not
    /// bound has an empty name.
    pub keys: Vec<String>,
    /// What each slot holds, in the slots' order. An empty slot holds none.
    pub contents: Vec<Option<crate::intent::BarContent>>,
    /// Every Force power the member can cast, each with whether the player
    /// hid it from the power wheel.
    pub powers: Vec<(crate::intent::BarContent, WheelEntry, bool)>,
    /// The feat attack lines the member knows.
    pub feats: Vec<(crate::intent::BarContent, WheelEntry)>,
    /// The item kinds the member carries, mines and stealth mode.
    pub items: Vec<(crate::intent::BarContent, WheelEntry)>,
}

/// A long hold under way (`ViewModel::long_hold`): the chord's buttons by
/// their settings names, the modifier first (`LeftTrigger`, `Start`), the
/// action's name, and how far the hold has gone, 0 to 1.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LongHoldView {
    pub buttons: Vec<String>,
    pub words: Vec<u8>,
    pub progress: f32,
    /// Its ring stands low, over the HUD's bottom row, not over the
    /// crosshair (Switch combat mode's, `hud_layer`).
    pub low: bool,
}

/// While the seat watches (spectating), the line that teaches how to
/// switch whom the camera follows (`hud_layer`'s, `Painter::follow_prompt`):
/// "[D-pad left] Previous   Following: Bastila   Next [D-pad right]".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FollowPromptView {
    /// Whom the camera follows.
    pub name: Vec<u8>,
    /// Follow previous's side, then Follow's (next).
    pub sides: [FollowSide; 2],
}

/// A side of the follow line (`FollowPromptView`): what switches that way.
/// A side with neither buttons nor a key is not drawn.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FollowSide {
    /// The buttons of its action's chord as the settings name them
    /// (`DPadLeft`; the chord modifier first), with a pad playing: drawn as
    /// the pictures of the pad's kind (`pad_kind`).
    pub buttons: Vec<String>,
    /// Its chord is a hold: "(hold)" is written after its buttons, as the
    /// HUD's other prompts and the Bindings list name a hold.
    pub held: bool,
    /// Its key's name (`N`), with the keys playing.
    pub key: Vec<u8>,
    /// How lit it is just after a press, 1 to 0, as a pager's side is
    /// (`paint::PRESSED`).
    pub pressed: f32,
}

/// What KOTOR's HUD shows of the player in play.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HudView {
    /// Current and most.
    pub hp: (i32, i32),
    pub fp: (i32, i32),
    pub portrait: Option<String>,
    /// The action bar's slots, left to right. While the keyboard is in
    /// use there are six, and more when a slot after the sixth holds
    /// something, up to that slot. While a controller is in use, the slots
    /// up to the last one its bindings reach (eight by default), those it
    /// does not reach among them marked so (`BarSlot::unreached`).
    pub bar: Vec<BarSlot>,
    /// The slots stand in a row on a controller too: a remote droid's three,
    /// on no face buttons, are no cross.
    pub row: bool,
    /// How far a controller's two sets of slots are through swapping
    /// (`screens::hud::two_sets`), eased: 0 at rest, the main set (slots 1
    /// to 4) whole; 1 swapped, the second set (5 to 8) whole.
    pub set_swap: f32,
    /// How lit each of a controller's two sets of slots is (0 to 1), easing
    /// (`screens::hud::HUD_CHORD_LIT`): the main set while the chord
    /// modifier is held, the second set while Second set is.
    pub set_lit: [f32; 2],
    /// The words over a bar slot, fading. They name the item that the slot
    /// moved on to. The tuple holds the slot, the words and their opacity.
    pub bar_label: Option<(usize, Vec<u8>, f32)>,
    /// The status icons lit (`LBL_JOURNAL`, `LBL_PLOTXP`, …): what the
    /// last status summary told, a moment ago.
    #[serde(with = "status_icons")]
    pub lit: Vec<CodeWords>,
    /// The character is in stealth mode (KOTOR's stealth toggle lit).
    pub stealth: bool,
    /// Whether the active character can enter stealth mode (carries a stealth
    /// field generator or Force Camouflage and has Stealth skill ranks).
    pub can_stealth: bool,
    /// The party is in solo mode (KOTOR's solo toggle lit): the companions
    /// stand where they are.
    pub solo: bool,
    /// The minimap, where the area has a picture.
    pub minimap: Option<MinimapView>,
    /// What the player is in, its portrait's icon (R10).
    pub busy: Option<Busy>,
    /// A poison runs in the character: its vitality bar drawn green.
    pub poisoned: bool,
    /// Its Stamina bar, while the Advanced rules are played and it holds a
    /// saber (`screens::hud::duel_bars`).
    pub duel: Option<DuelBars>,
    /// KOTOR 2's Form slot, for a character who knows a lightsaber Form or a
    /// Force Form: the icon of the Form in use and the next-Form key. Its
    /// icon is dimmed while the Form does nothing, as a lightsaber Form
    /// does without a lightsaber in the right hand (`screens::hud::FORM`).
    pub form: Option<BarSlot>,
    /// The feat slot, for a character whose weapon in hand has a choice of
    /// feat attacks: the icon of the feat attack in use (none while it uses
    /// none) and the next-feat key (`screens::hud::FEAT`).
    pub feat: Option<BarSlot>,
    /// Real carried-item / known-power personal action bar slots (`0..6`) when
    /// a switchable classic combat mode is active (0: Self Force Powers,
    /// 1: Medpacs/Repair, 2: Stims, 3: Shields/Antidotes, 4: Grenades/Mines,
    /// 5: TSL Forms). Empty outside live classic gameplay.
    pub classic_bar: Vec<BarSlot>,
}

impl HudView {
    /// The slots after the action bar's own, in the order of
    /// `screens::hud::EXTRA`: the Form slot, then the feat slot.
    pub fn extra(&self) -> [Option<&BarSlot>; 2] {
        [self.form.as_ref(), self.feat.as_ref()]
    }
}

/// A fighter's one duel bar, which a player reads as Stamina: how much of
/// its block points are left.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DuelBars {
    pub points: Bar,
}

/// A bar: how full (0 to 1) and its colour, its alpha dimmed while it
/// flashes off.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bar {
    pub share: f32,
    pub color: [f32; 4],
}

/// The health bar and (for enemies that use Stamina) the Stamina bar over
/// an enemy's head (`screens::floaty::bars`): the point over it, as shares
/// of the window across and down, and how faded with distance (1 near, 0
/// gone).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OverheadView {
    pub over: [f32; 2],
    pub alpha: f32,
    pub bars: Option<DuelBars>,
    /// Its vitality, drawn in red above the Stamina bar (or directly over
    /// the head when the enemy has no Stamina bar).
    pub health: Bar,
}

/// The HUD's minimap: the area's picture (`lbl_map<area>`), where the
/// player stands on it (fractions of the whole texture, across and down),
/// how far the arrow turns from pointing up (radians, clockwise), the
/// share of the picture's width the map uses, and what of it the party
/// has explored.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MinimapView {
    pub picture: String,
    pub at: [f32; 2],
    pub spin: f32,
    pub used: f32,
    pub fog: Option<FogView>,
}

/// What the HUD's target block shows (`docs/UI.md`): the target's name,
/// its vitality (a creature's), what may be
/// done to it and which is chosen; `busy` while the player walks there or
/// holds a revive;
/// `progress` (0 to 1) while a revive is under way, of the downed member
/// targeted or, on the downed player's own screen, of itself, its
/// reviver named (I30 P11).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetView {
    pub name: Vec<u8>,
    /// A foe: its name and vitality drawn red.
    pub hostile: bool,
    pub hp: Option<(i32, i32)>,
    /// A poison runs in it: its vitality drawn with the poisoned bar.
    pub poisoned: bool,
    pub actions: Vec<TargetAction>,
    pub selected: usize,
    /// The keyboard picks among the actions, as a pad does, so the chosen one
    /// stays lit in KOTOR's own HUD too.
    pub by_keys: bool,
    pub busy: bool,
    pub progress: Option<f32>,
    /// Where the target's menu point is on the screen (`TargetPoint`), for
    /// KOTOR 2's target block that floats over it (`screens::hud::floated`).
    pub point: Option<TargetPoint>,
    /// Where the middle of the target is on the screen and how large it
    /// looks there (`TargetReticle`), for the reticle drawn round it
    /// (`screens::hud::interaction_reticle`).
    pub reticle: Option<TargetReticle>,
    /// The way from the middle of the screen to the target while it is off
    /// the screen (`TargetArrow`), for the small arrow near the side of the
    /// screen that points to it (`screens::hud::offscreen_arrow`). The game
    /// fills it only while the Reticle Settings page shows the arrow for
    /// this kind of target.
    pub arrow: Option<TargetArrow>,
    /// The pad's buttons that move the chosen action back and on, as two
    /// textures (`icons::pad_texture`). The game fills them only while a pad
    /// plays and the target offers more than one action, and the block
    /// draws them beside its slots (`screens::hud::cycle_badges`).
    pub cycle: Option<[String; 2]>,
    /// The pad's button that uses each action at once, as a texture, where
    /// one does while a pad plays: drawn at the top of its slot.
    pub direct: Vec<Option<String>>,
    /// True while Classic KOTOR's 3-column hostile-creature combat menu is
    /// active for this target (so hostile mines/placeables still route clicks
    /// through `Click::TargetAction` for Disable/Recover/Bash).
    pub classic_columns: bool,
}

/// A target's menu point on the screen, as KOTOR 2 finds it: 1.75 metres
/// over a creature's feet (2 metres over Zaalbar's and HK-47's), the top of
/// any other object. `at` is in shares of the window across and down, and
/// may lie outside 0 to 1. A point behind the camera is projected through
/// it, so its `at` comes out mirrored, and `behind` says so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetPoint {
    pub at: [f32; 2],
    pub behind: bool,
}

/// The target as the reticle round it sees it on the screen. `at` is the
/// middle of the target's pick volume, in shares of the window across and
/// down. `tall` is how high the volume's width looks at that distance, as a
/// share of the window's height. The game leaves the reticle out while the
/// middle is behind the camera.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetReticle {
    pub at: [f32; 2],
    pub tall: f32,
    /// How the reticle is drawn. A target that is not hostile always takes
    /// `ReticleStyle::Vanilla`. A hostile one takes the Reticle option
    /// "Enemy reticle style" (`draw::ENEMY_RETICLE_STYLE`).
    pub style: ReticleStyle,
    /// How far the Dot style's ring has swollen just after the lock went to
    /// another enemy, from 0 (its usual size) to 1 (`game::lock_on`).
    pub pulse: f32,
    /// How far the reticle has faded out, from 0 (drawn in full) to 1 (not
    /// drawn): an enemy's Vanilla reticle fades in and out as the target
    /// glow does (`game::target_view::project`).
    pub faded: f32,
    /// The reticle is on the enemy locked onto (`game::lock_on`). The Dot
    /// style is drawn in the interface colour then, and in the HUD's enemy
    /// red on an enemy looked at without the lock.
    pub locked: bool,
    /// The target is not an enemy: its Dot (the non-enemy reticle style
    /// "Dot") is drawn white.
    #[serde(default)]
    pub friendly: bool,
}

/// How the interaction reticle round a hostile target is drawn
/// (`screens::hud::interaction_reticle`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReticleStyle {
    /// The games' own combat reticle: four red arrows pointing in.
    #[default]
    Vanilla,
    /// A thin white glow round the enemy's outline. Its look is merged from
    /// another branch. Until then it is drawn as `Vanilla`.
    Glow,
    /// The crosshair's dot, in its size and colour, on the target's chest,
    /// with a thin white glow round the dot alone.
    Dot,
}

/// The way to a target that is off the screen, as the off-screen arrow
/// points (`screens::hud::offscreen_arrow`). `toward` is a unit vector on
/// the screen, x to the right and y down, measured in pixels so that the
/// window's shape is already allowed for. A target behind the camera points
/// to the side it is on, not through the middle of the screen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetArrow {
    pub toward: [f32; 2],
}

/// One thing that may be done to a target: its icon and its words.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TargetAction {
    pub icon: String,
    pub label: Vec<u8>,
    /// True when this target column has multiple cycleable entries (combat
    /// feats, Force powers, grenades) so `BTN_TARGETUP#`/`BTN_TARGETDOWN#`
    /// should show in classic combat mode.
    pub cycle: bool,
    /// How many of the item the party carries, shown over the icon, as
    /// KOTOR shows a grenade's stack in a hostile's third column.
    pub count: Option<u16>,
}

/// A computer's conversation (its DLG's `ConversationType` 1) as its
/// screen shows it: the line, the replies offered (none while the line's
/// one reply is silent), and the player's Computer Use and Repair ranks
/// with the spikes and parts the party carries.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ComputerView {
    pub message: Vec<u8>,
    pub replies: Vec<Vec<u8>>,
    /// Replies that only the host may take directly (story replies, R5):
    /// shown dimmed to a guest, matching `DialogView::host_only`.
    pub host_only: Vec<bool>,
    /// True while a guest has clicked a host-only reply and is waiting for
    /// the host to approve or decline the request (R5).
    pub asking: bool,
    pub computer_use: i32,
    pub spikes: u32,
    pub repair: i32,
    pub parts: u32,
    /// The Leave row under the replies and its key, as the conversation
    /// screen's (`DialogView::leave`).
    pub leave: Option<bool>,
    pub leave_key: Vec<u8>,
}

/// The Debug Mode character page (`screens::debug_character`): its title,
/// its rows, and whether its Restore button shows (only for a player's own
/// character).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DebugCharacterView {
    pub title: Vec<u8>,
    pub rows: Vec<OptionRowView>,
    pub restore: bool,
}

/// A row of an options list whose value is stepped with its arrows: its
/// name, its value and what the description box says of it, in the game's
/// code page. A `fixed` row only shows its value, with no arrows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OptionRowView {
    pub name: Vec<u8>,
    pub value: Vec<u8>,
    pub help: Vec<u8>,
    pub fixed: bool,
}

/// A saved game as the save and load screens list it: its folder's id,
/// the name it was given, whose game it is when it is a copy of a host's
/// save (shown beside the name, never part of it), the area's name and
/// module, and when it was saved, as shown.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveView {
    pub id: String,
    pub name: String,
    pub from: Option<String>,
    pub area: String,
    pub module: String,
    pub when: String,
    /// A console command changed the game before this save
    /// (`saves::Meta::cheats`).
    pub cheats: bool,
    /// The character it is of, as the save screens group the saves
    /// (`saves::character_key`). None for a save that recorded no
    /// character: those are grouped together. In play, `here` holds the
    /// character played.
    pub character: Option<String>,
    /// The character's name, shown over the save's picture.
    pub pc: String,
    /// The player bookmarked it (`saves::Meta::bookmarked`).
    pub bookmarked: bool,
    /// The portraits of the party members when it was saved, the leader's
    /// first (`saves::Meta::party`). Empty for a save made before saves
    /// recorded their party.
    pub party: Vec<String>,
    /// How long the game had been played when it was saved, in seconds
    /// (`saves::Meta::played`). None for a save made before saves recorded
    /// it.
    pub played: Option<u64>,
    /// The texture of its screenshot (`assets::SHOT_PREFIX`), taken as it
    /// was saved. None for an autosave, and for a save made before saves
    /// kept screenshots: those show their area's loading picture.
    pub shot: Option<String>,
    /// The save's raw name from `meta.json` before display prefixes or
    /// suffixes (such as `"Autosave: "` or `" (damaged)"`). Used when
    /// renaming so prefixes are not duplicated on reload.
    #[serde(default)]
    pub raw_name: Option<String>,
    /// Whether the save failed integrity verification and cannot be loaded.
    #[serde(default)]
    pub damaged: bool,
}

/// One screen module of the UI catalogue as its list shows it: its status
/// in the audit and its stories.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogueScreen {
    pub module: String,
    pub status: String,
    pub stories: Vec<CatalogueStory>,
}

/// A story of the catalogue's list: its name, and the games (`k1`, `tsl`) it
/// is drawn on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogueStory {
    pub name: String,
    pub games: Vec<String>,
}

/// The whole party down (I30 P13): whether this player hosts, whose Load
/// loads the latest save for everyone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LostView {
    pub host: bool,
}

/// A planet the galaxy map shows (a `planetary.2da` row the scripts made
/// available): its button's tag (`guitag`), name, description and model,
/// the picture its button shows (`icon`), and whether the party may travel
/// there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlanetView {
    pub row: u8,
    pub tag: String,
    pub name: Vec<u8>,
    pub description: Vec<u8>,
    pub model: Option<String>,
    pub icon: Option<String>,
    pub selectable: bool,
}

/// The galaxy map a script showed (`ShowGalaxyMap`): the planets it shows,
/// the one it opened on (where the party is, if the script knew), and
/// whether this player
/// decides where it goes (the host, I30 P6).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GalaxyView {
    pub planets: Vec<PlanetView>,
    /// Every `planetary.2da` row's button tag (`guitag`), available or not.
    /// A mod's planet buttons may have any tag, and the map hides those of
    /// the planets not available.
    pub buttons: Vec<String>,
    pub current: Option<u8>,
    pub host: bool,
}

/// The co-op lobby as the lobby screen shows it, made by the game from the
/// host's lobby state. Game text (names, classes, the area) is in the
/// game's code page. Player names are shown as their games sent them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LobbyView {
    /// This player hosts the lobby.
    pub host: bool,
    /// This player's slot (0 is the host's).
    pub own_slot: usize,
    /// The save about to be played; `None` while the host chooses one.
    pub save: Option<LobbySaveView>,
    /// The saber rules and the collision, by their settings values.
    pub saber_rules: String,
    /// Whether this lobby's session requires Jedi Academy (`true`: Real-Time +
    /// Classic; `false`: Classic KOTOR only, JA-free).
    pub ja_assets: bool,
    /// Whether the host has Jedi Academy installed (allows switching away from
    /// Classic-only).
    pub host_has_ja: bool,
    /// Names of lobby players who do not have Jedi Academy installed.
    pub missing_ja: Vec<String>,
    /// Names of the guests who have other mods than the host in the session
    /// that the lobby is set to. Only the host's lobby knows them.
    pub other_mods: Vec<String>,
    pub collision: String,
    /// Whether a reply a player takes is shown to the other players in a
    /// conversation before it runs ("Show chosen replies").
    pub show_replies: bool,
    /// Who may use console commands that change the game, by its settings
    /// value (`screens::options::CHEAT_RULES`).
    pub cheats: String,
    /// The story's character and who plays it; `None` while the host
    /// chooses a save.
    pub hero: Option<LobbyHeroView>,
    /// Every recruited companion, in the party selection screen's order.
    pub companions: Vec<LobbyCompanionView>,
    /// The three player slots, the host's first.
    pub slots: [Option<LobbySlotView>; 3],
    /// Where friends join ("192.168.1.20:7777"), shown to the host.
    pub address: String,
    /// Optional STUN join code ("K4P-9TX"), shown to the host beside `address`.
    pub join_code: Option<String>,
    /// Steam is running, so Invite Friends is offered.
    pub steam: bool,
}

/// The save a lobby is about to play: its name, area and game, when it was
/// saved (a date), and the party's names, the main character's first.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LobbySaveView {
    pub name: Vec<u8>,
    pub area: Vec<u8>,
    #[serde(with = "some_game")]
    pub game: Option<vfs::Game>,
    pub saved: String,
    pub party: Vec<Vec<u8>>,
}

/// The story's character, first in the lobby's Companions row: its name
/// (game text), its portrait, and the slot and name of its player.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LobbyHeroView {
    pub name: Vec<u8>,
    pub portrait: Option<String>,
    pub slot: usize,
    pub player: String,
}

/// A recruited companion in the lobby's Companions row.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LobbyCompanionView {
    pub npc: u8,
    pub name: Vec<u8>,
    pub portrait: Option<String>,
    pub state: LobbyCompanionState,
}

/// Who has a companion in the lobby.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LobbyCompanionState {
    /// No player has the companion, and it is not in the party.
    #[default]
    Free,
    /// The player in this slot, named so, plays the companion.
    Played { slot: usize, player: String },
    /// The game controls the companion in the party.
    WithParty,
    /// The story has taken the companion away.
    Unavailable,
}

/// A player slot in the lobby: the player's name, the character they play
/// (its name, class and level, and portrait), their state, and their
/// connection's delay (guests only).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LobbySlotView {
    pub player: String,
    pub character: Vec<u8>,
    pub class_level: Vec<u8>,
    pub portrait: Option<String>,
    pub droid: bool,
    pub state: LobbySlotState,
    pub delay_ms: Option<u16>,
}

/// A lobby slot's state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LobbySlotState {
    Host,
    #[default]
    Choosing,
    Ready,
    /// The guest's connection has measured no round trip yet.
    Connecting,
}

/// A companion the party selection screen offers: its portrait
/// (`portraits.2da`'s, by its template's `PortraitId`), its name, and
/// whether the player may pick it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompanionView {
    pub portrait: Option<String>,
    /// Its `appearance.2da` row and what it wears on its body (an item
    /// template), for its 3D view.
    pub appearance: Option<u16>,
    pub armour: Option<String>,
    /// Its alignment, which its 3D view is dressed for (none known: a new
    /// character's).
    pub good_evil: Option<u8>,
    pub name: Vec<u8>,
    pub selectable: bool,
}

/// The party table as the party selection screen shows it
/// (`screens::party`, from the host's `sim::notice::Roster`): each
/// companion by `NPC_*` number (none: not available), those picked as the
/// screen opens (`Roster::opening`: the forced alone when its script forces
/// any, else the party), those the screen's script puts in whatever is
/// picked, whether a script showed it, whether the player may back out of
/// it, and whether the screen may change the party.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PartySelectionView {
    /// The companion slots the campaign has (its own layout's).
    pub slots: usize,
    pub companions: Vec<Option<CompanionView>>,
    pub opening: Vec<u8>,
    pub forced: Vec<u8>,
    pub open: bool,
    pub cancel: bool,
    pub change: PartyChange,
}

/// Whether the party selection screen may change the party: a script's
/// always may; the one a player opened in play may (KOTOR 2), shows the
/// table only (KOTOR 1, or a co-op guest), or is refused for a reason the
/// player is told in a message box (its talk-table line).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartyChange {
    #[default]
    May,
    LookOnly,
    Refused(u32),
}

/// A bark as the bubble shows it (`launcher::bark_view`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarkView {
    /// The words, in the game's code page.
    pub text: Vec<u8>,
    /// The point over the speaker's head, as shares of the window across
    /// and down; none when the speaker is not drawn.
    pub over: Option<[f32; 2]>,
}

/// The combat arena's panel (`screens::arena_panel`): its title and a row
/// per key, in the game's code page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArenaPanelView {
    pub title: Vec<u8>,
    pub rows: Vec<ArenaRow>,
}

/// A key of the arena's panel: the key, what it does, and its state (empty
/// for none), bright when `on`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArenaRow {
    pub key: Vec<u8>,
    pub words: Vec<u8>,
    pub state: Vec<u8>,
    pub on: bool,
}

/// The console while it is open (`screens::console`): its log, the line
/// being typed with its caret, and the words Tab offers for the word under
/// the caret. All of it is in the game's code page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConsoleView {
    /// The log, oldest line first.
    pub log: Vec<ConsoleLine>,
    /// How many lines of the log are scrolled away under its foot.
    pub scrolled: usize,
    pub input: Vec<u8>,
    /// How many bytes of `input` are before the caret.
    pub caret: usize,
    /// The caret shows in this frame (it blinks).
    pub blink: bool,
    /// The words suggested for the word being typed, and the one the
    /// player picked, if any.
    pub candidates: Vec<ConsoleChoice>,
    pub chosen: Option<usize>,
    /// The arguments still to type, drawn dim after the line (`TEMPLATE
    /// [COUNT]`).
    pub hint: Vec<u8>,
}

/// A word Tab offers in the console, and the game's name for what it names
/// (an item's name beside its template), empty when there is none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConsoleChoice {
    pub word: Vec<u8>,
    pub name: Vec<u8>,
}

/// A line of the console's log, and whether it tells of a mistake (drawn
/// in KOTOR 2's red).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConsoleLine {
    pub text: Vec<u8>,
    pub error: bool,
}

/// Words floating over a creature's head (`screens::floaty`,
/// `launcher::floaty_view`): a kill's XP over its dead.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FloatyView {
    /// The words, in the game's code page.
    pub text: Vec<u8>,
    pub color: [f32; 3],
    /// How much of it is left to fade: 1 new, 0 gone.
    pub alpha: f32,
    /// The point over its creature's head, as shares of the window across
    /// and down.
    pub over: [f32; 2],
    /// How many newer ones over the same creature stand under it.
    pub stacked: usize,
}

/// KOTOR's status summary as it stands at the window's right edge
/// (`screens::status_summary`): its rows that apply, each the layout's
/// row (`Row`) with its words in the game's code page ("Experience Points
/// (XP) Received: 200"), in the layout's order.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SummaryView {
    pub rows: Vec<(crate::screens::status_summary::Row, Vec<u8>)>,
    /// How far it has faded in (0 not yet shown, 1 fully shown) and how
    /// much of it is left to fade out (1 new, 0 gone).
    pub slide: f32,
    pub alpha: f32,
    /// A datapad's row shows the datapad's own icon in the row's icon place.
    pub icon: Option<String>,
    /// A line under the rows: a binding and what pressing it does ("J Read
    /// datapad"). There is none when the action has no binding on the
    /// device the player plays with.
    pub prompt: Option<(KeyLabel, Vec<u8>)>,
    /// KOTOR 2's OK button under the rows, which closes the summary. It is
    /// `Some(true)` while the pointer is over the button, and `None` for a
    /// summary without the button.
    pub ok: Option<bool>,
}

/// A cinematic conversation as its screen shows it (`screens::dialog`,
/// `launcher::dialogue_view`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DialogView {
    /// The line said, in the game's code page.
    pub said: Vec<u8>,
    /// The replies offered, "1. …", on the player's turn (the line has
    /// played); none while it plays.
    pub replies: Vec<Vec<u8>>,
    /// The reply highlighted.
    pub focus: u8,
    /// First visible reply row when the replies overflow the bottom bar.
    pub scroll: usize,
    /// In a session of more than one seat, who points at which reply (its
    /// place, the seats' names); none alone.
    pub marks: Option<Vec<(u8, Vec<u8>)>>,
    /// By place, the replies only the host takes (the story's, I30 P6),
    /// drawn faded: this player points at them; empty where it takes all.
    pub host_only: Vec<bool>,
    /// The Leave row under the replies (R6): none where this player may not
    /// leave (alone, watching, a guest in a party conversation), faded while
    /// the conversation is locked, offered while it is not.
    pub leave: Option<bool>,
    /// The key that leaves, as the row names it.
    pub leave_key: Vec<u8>,
    /// The speaker's display name (UTF-8), when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// Parsed leading `[Tag]` (e.g. `"Persuade"`, `"Dark Side"`) for each
    /// reply in `replies`. Empty in older captures (`serde(default)`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reply_tags: Vec<Option<String>>,
    /// Clean reply body text (stripped of leading `"N. "` and `[Tag]`) for
    /// each reply in `replies`. Empty in older captures (`serde(default)`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reply_bodies: Vec<String>,
}

/// Strips a leading `[Tag]` prefix (such as `[Persuade]`, `[Awareness]`,
/// `[Dark Side]`, `[Light Side]`, `[Force Persuade]`) from a dialogue reply,
/// returning `(Some(tag), clean_body)` or `(None, trimmed_input)`.
pub fn parse_reply_tag(text: &str) -> (Option<String>, String) {
    let trimmed = text.trim();
    if let Some(rest) = trimmed.strip_prefix('[')
        && let Some(end) = rest.find(']')
    {
        let tag = rest[..end].trim();
        if !tag.is_empty() && tag.len() <= 32 {
            let body = rest[end + 1..].trim_start();
            return (Some(tag.to_string()), body.to_string());
        }
    }
    (None, trimmed.to_string())
}

/// The requests to join a guest's conversation (R5) as the host's card
/// shows them: each asking guest's name and the NPC's, in the order they
/// came, and the keys that accept and end the first, or why those keys
/// wait (a ready check up, whose ready key is the accept key by default;
/// the host down), shown in their place.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RequestsView {
    pub asks: Vec<(Vec<u8>, Vec<u8>)>,
    /// Which of `asks` come from a computer's screen, in the same order (one
    /// missing does not). Accepting such a request lets the guest's choice
    /// run and brings the host nowhere, so the card says so.
    pub computers: Vec<bool>,
    pub accept: Vec<u8>,
    pub end: Vec<u8>,
    #[serde(with = "answer_wait")]
    pub waiting: Option<CodeWords>,
}

/// A break and a ready check as this player's screens show them
/// (`launcher::party_calls`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CallsView {
    /// The line over everything: "Paused by player 2", or the ready check's
    /// prompt; none for neither.
    pub banner: Option<String>,
    /// Whether the line only says "Paused". This is the line of a break in a
    /// game with one player. A switchable combat mode that says why the game
    /// paused shows its own words in its place (`screens::hud::calls_shown`).
    pub only_paused: bool,
    /// What the in-game menu's break button does.
    pub button: BreakButton,
}

/// The in-game menu's break button (KOTOR's autopause button).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BreakButton {
    #[default]
    Break,
    Resume,
    /// Greyed: another player's break this one cannot end.
    Off,
}

/// A pazaak card as its screens show it: the words on its face and its
/// art (a texture); a hand card whose sign is the player's choice has its
/// face for each choice, by `minus | two << 1` (TSL's ±1/2 alone takes
/// `two`), and its art turned negative.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PazaakCard {
    pub face: String,
    pub art: String,
    pub signed: Option<[String; 4]>,
    pub minus_art: String,
    pub sized: bool,
}

/// One side of the pazaak table: its cards in play, its hand by slot (the
/// opponent's face down: art only), its total, the sets it won, whether it
/// stands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PazaakSide {
    pub table: Vec<PazaakCard>,
    pub hand: [Option<PazaakCard>; 4],
    pub total: i32,
    pub sets: u8,
    pub stood: bool,
}

/// Which of pazaak's three screens a match is at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum PazaakStage {
    #[default]
    Wager,
    Setup,
    Game,
}

/// A card the side deck may be chosen from: its number (the item's
/// `ModelVariation`), how many the party has, and how it shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PazaakOffer {
    pub card: u8,
    pub count: u8,
    pub look: PazaakCard,
}

/// Another player's pazaak table this player watches (R9a): that player's
/// name, for the title ("Watching Carth"), the name of the key that
/// leaves, for the Leave button ("Leave (L)"), the stage its player is at
/// (the watcher sees the table throughout: a wager or a side deck being
/// chosen is told in words), and why the match is paused, if it is (R39:
/// told in words too, the table kept).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PazaakWatch {
    pub name: Vec<u8>,
    pub leave_key: Vec<u8>,
    pub stage: PazaakStage,
    pub held: Option<PazaakHeld>,
}

/// Why a watched match is paused (R39, `sim::pazaak::Match`): its player's
/// seat dropped (`away`), or its player was hurt and is still in a fight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PazaakHeld {
    Away,
    Hurt,
}

/// A set's or the match's result over the table: its player's talk-table
/// line ("You have won the set."), or a watcher's words ("Carth won the
/// set.").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PazaakTold {
    Line(u32),
    Said(Vec<u8>),
}

/// A pazaak match (`sim::pazaak::Match`) as its screens show it: whether
/// this player watches it rather than plays it, the most it may wager, the
/// cards offered, the two sides (the player's first), whose turn, the set's
/// or match's result shown, and the art of a set won
/// and of the backs of cards.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PazaakView {
    pub stage: PazaakStage,
    pub watching: Option<PazaakWatch>,
    pub most: i32,
    /// "Maximum wager: N", in the game's words.
    pub maximum: Vec<u8>,
    pub offers: Vec<PazaakOffer>,
    pub sides: [PazaakSide; 2],
    /// Whose turn it is (0 the player's, 1 the opponent's); none between
    /// sets.
    pub turn: Option<usize>,
    pub told: Option<PazaakTold>,
    pub mark: String,
}

impl PazaakView {
    /// This player plays the match (none of it is read-only).
    pub fn plays(&self) -> bool {
        self.watching.is_none()
    }
}

/// A way the game's window may be shown (the graphics menu's Window Mode
/// and Resolution rows): its mode
/// (`window`, `borderless` or `fullscreen`), its size in the screen's
/// pixels (`1920x1080`; none for borderless, the screen's own), how the
/// list says it, and whether the window is shown so now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayChoice {
    pub mode: String,
    pub size: String,
    pub label: String,
    pub current: bool,
}

/// Whether the area being played has water and grass, which the graphics
/// menu's Modern Water and Grass rows only change where there is some.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AreaHas {
    pub water: bool,
    pub grass: bool,
}

/// The name of the duel rules, the Advanced rules, as
/// `ViewModel::session_rules` holds it (`SaberRules::name`).
pub const DUEL_RULES: &str = "advanced";

/// What the Combat Mode options page offers (`screens::combat_options`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CombatOptionsView {
    /// Jedi Academy's files are not mounted. The Jedi Academy and Advanced
    /// combat modes are greyed, and the first mod mode is the default.
    pub ja_missing: bool,
    /// Jedi Academy is installed, and the player turned it off for the
    /// active profile or for this run. `ja_missing` is true then too.
    pub ja_off: bool,
    /// Real-time combat (`combat-action`) is not compiled into this build, so
    /// Jedi Academy and Advanced are omitted from the combat mode choices.
    pub action_combat_missing: bool,
    /// A non-switchable combat mode is permanently active and no switchable
    /// mode is available, so the Options page hides the Combat Mode row.
    pub combat_mode_fixed: bool,
    /// Each switchable `[sim]` mode of the active profile, in load order.
    pub modes: Vec<CombatModeView>,
    /// The `[settings.<key>]` options of each mod that declares any.
    pub mod_settings: Vec<ModSettingsView>,
}

impl CombatOptionsView {
    /// True when there is nothing to show beyond the built-in rows, so
    /// captures without mods stay as they were.
    pub fn is_empty(&self) -> bool {
        *self == CombatOptionsView::default()
    }
}

/// One switchable `[sim]` mode.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CombatModeView {
    pub mod_id: String,
    /// The mod's `[sim].mode_title`, or its id when it has none.
    pub title: String,
}

/// A set of controls the controller menu shows on a page of its own: the
/// game's own controls but those it leaves out, and the controls of its
/// own mods. Jedi Academy's (Advanced's too) leaves none out and has no
/// mods of its own; Classic leaves out what it turns off; a mod's own
/// (`[controls]`) what it names.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PadSet {
    /// `ja`, or the mod's id.
    pub id: String,
    /// Its name on the menu's switch.
    pub name: String,
    /// The settings' names of the actions it leaves out: the game's own
    /// (`pad.jump`) and mods' (`modpad.<mod>.<input>`).
    pub off: Vec<String>,
    /// It leaves out every one of the game's own actions.
    pub all_off: bool,
    /// Whether its buttons may differ with a gun, where it says so: with
    /// `false` no "Guns" binding acts or shows
    /// (`game::settings::Settings::pads`); with `true` their switch always
    /// shows (`control_sets::guns`).
    pub guns: Option<bool>,
    /// The game's own actions, by their settings' names, that do nothing in play
    /// while it is in use, with a button or a key: what a mod's combat mode
    /// leaves out (`game::settings::Settings::played_pads`).
    pub stops: Vec<String>,
    /// Nor does the left stick walk.
    pub still: bool,
    /// What it calls the game's own actions, by their settings' names
    /// (`game::settings::Settings::renamed`).
    pub names: Vec<(String, String)>,
    /// What it calls "Any weapon" and "Guns", each empty where it does not
    /// (`control_sets::weapon_words`).
    pub weapons: [String; 2],
    /// The shorter wordings of any name it shows, by the name in full, the
    /// longest first (`control_sets::forms`): each place shows the longest it
    /// has room for.
    pub shorter: Vec<(String, Vec<String>)>,
    /// It has bindings, presets and Custom bindings of its own
    /// (`game::settings::Settings::switch_pad_set`): Jedi Academy's and each
    /// combat mode's, which can be in force. A mod's set that is no mode's
    /// never is, so the game's own controls on its page are those in use.
    pub binds: bool,
    /// The mods whose controls are shown on its page alone.
    pub mods: Vec<String>,
    /// What it binds by default that Jedi Academy's does not, by the actions'
    /// names, each with its chord: its Default preset has them, and it starts
    /// with them (`game::settings::Settings::switch_pad_set`).
    pub defaults: Vec<(String, String)>,
    /// The actions among them that Old Controls has on that chord too, whatever
    /// it had: what the mode needs, or whose button then it has now.
    pub always: Vec<String>,
    /// Its own controls' buttons that Old Controls has otherwise than by
    /// default, by their settings' names: those they had before the update.
    pub old: Vec<(String, String)>,
    /// Its own controls with their default buttons, by their settings' names,
    /// so that one put back on its default is as it was.
    pub own: Vec<(String, String)>,
    /// Its own controls whose button, held, lets those of `pick_steps` (up and
    /// down) choose what they use, by their settings' names.
    pub picks: Vec<String>,
    pub pick_steps: [String; 2],
    /// What its Default preset is for, the longest wording first; where empty,
    /// the menu says it is the mode's default.
    pub about: Vec<String>,
    /// Its built-in presets besides Default, as Jedi Academy has LT Block.
    pub presets: Vec<SetPreset>,
    /// The sections its controls are listed in besides the game's own
    /// (`key_mapping::grouped`): each heading with its controls, by their
    /// settings' names or the set's own inputs' ids, in the order listed.
    pub sections: Vec<(String, Vec<String>)>,
    /// What the mode does with a button that is no action's binding, as lines
    /// of the Layout tab's callouts.
    pub notes: Vec<PadNote>,
    /// What it makes of the keyboard's and the mouse's bindings.
    pub keys: KeySet,
}

/// A built-in preset of a set of controls (`PadSet::presets`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SetPreset {
    /// The name it is shown by.
    pub title: String,
    /// The mod that adds it to a mode not its own: empty for the mode's own.
    #[serde(default)]
    pub from: String,
    /// What it is for, the longest wording first.
    pub about: Vec<String>,
    /// What it binds otherwise than the set's Default: the game's actions by
    /// their names, and the set's own controls by their settings' names.
    pub binds: Vec<(String, String)>,
}

/// What a set of controls makes of the keyboard's and the mouse's bindings
/// (`PadSet::keys`), as Mouse and Keyboard shows them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KeySet {
    /// The settings' names of the actions a key does nothing for.
    pub off: Vec<String>,
    /// The keys it has by default that Jedi Academy's does not, by the
    /// actions' names.
    pub defaults: Vec<(String, String)>,
    /// The actions that do something else there, each with what it does
    /// (Strafe left turns the camera).
    pub named: Vec<(String, String)>,
}

/// A line of a callout for what a mode does with a button besides what is
/// bound there (`PadSet::notes`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PadNote {
    /// The button (`RightThumb`), or an action (`PAD_NOTE_ACTION` and its
    /// name) for the button that action is on.
    pub on: String,
    /// The line, `{with}` the chord modifier's name.
    pub words: String,
    /// It is on the chord modifier: shown only while that is bound.
    pub chorded: bool,
}

/// The start of a note's action (`PadNote::on`).
pub const PAD_NOTE_ACTION: &str = "pad.";

/// One mod's `[settings.<key>]` options.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModSettingsView {
    pub mod_id: String,
    /// The mod's name as the page shows it above its options.
    pub title: String,
    pub settings: Vec<ModSettingView>,
}

/// One `[settings.<key>]` option of a mod.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ModSettingView {
    pub key: String,
    pub title: String,
    pub help: String,
    pub kind: ModSettingKind,
}

/// The values a mod option takes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ModSettingKind {
    /// On or off.
    Bool { default: bool },
    /// One of a list of values, each with its words.
    Enum {
        values: Vec<(String, String)>,
        default: String,
    },
    /// A whole number from `min` to `max` in steps of `step`.
    Int {
        min: i64,
        max: i64,
        step: i64,
        default: i64,
    },
    /// A decimal number stepped by `step`.
    Float { default: f32, step: f32 },
    /// A text value (shown read-only in the options list).
    Text { default: String },
}

impl Default for ModSettingKind {
    fn default() -> Self {
        ModSettingKind::Bool { default: false }
    }
}

/// How a save on the controller menu went (`ViewModel::pad_saved`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PadSaved {
    /// The bindings in use back into the custom preset they came from.
    To,
    /// The bindings in use, from a built-in preset or none, into an empty
    /// slot.
    As,
    /// The bindings in use, from a custom preset, into an empty slot (Save
    /// as new).
    New,
    /// Into a slot that held a preset, over it (the save box).
    Over,
    /// A saved preset written as a mod to share, by its file's name.
    Shared,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewModel {
    /// The party member the in-game pages show (`viewed`'s).
    pub character: Option<CharacterView>,
    /// The party: the player's own character, then its companions.
    pub party: Vec<MemberView>,
    /// Which of `party` the pages show (the menu bar's portraits choose;
    /// the player's own while no page is open).
    pub viewed: usize,
    /// The party has fallen (`screens::lost`).
    pub lost: Option<LostView>,
    pub map: Option<MapView>,
    /// The players in the session, by seat.
    pub players: Vec<String>,
    pub loot: Option<LootView>,
    /// What the game told this player, oldest first.
    pub feedback: Vec<String>,
    /// The conversation lines and the fighting seen, oldest first (the
    /// messages page's Dialog and Combat tabs).
    pub dialog_log: Vec<String>,
    pub combat_log: Vec<String>,
    /// Each setting by its key (`mouse.sensitivity` = `0.5`).
    pub settings: std::collections::BTreeMap<String, String>,
    /// Movie Duels is installed beside Jedi Academy: the sabers' page
    /// offers its saber rules, hilts and stances (greyed without it).
    pub movie_duels: bool,
    /// Movie Duels' archives are there, but its stances or hilts are not
    /// in them: the greyed rows say that it is missing files.
    pub movie_duels_incomplete: bool,
    /// The Movie Duels skeletons a character may be given a stance from
    /// on the character page (`CharacterView::stance_setting`), by folder,
    /// and the name each shows. None while the level has no stance sets.
    pub stances: Vec<(String, String)>,
    /// The saber rules of the session that runs (`ja`, `mda`). A session
    /// keeps the rules it started with. None in the main menu.
    pub session_rules: Option<String>,
    pub keys: Vec<KeyRow>,
    /// The keyboard's and the mouse's bindings as the defaults have them,
    /// for Mouse and Keyboard's Default and its rows' colours.
    pub key_defaults: Vec<KeyRow>,
    /// The mouse's settings as the defaults have them (`mouse.sensitivity`,
    /// `camera.invert`), for Mouse and Keyboard's Settings tab's Default.
    pub mouse_defaults: Vec<(String, String)>,
    /// The pad's bindings (`key` a chord's name, `LB+South`; empty unbound),
    /// on the key mapping's controller tab.
    pub pad_keys: Vec<KeyRow>,
    /// The sets of controls the controller menu can show (`PadSet`): Jedi
    /// Academy's first, then each combat mode's and each mod's own
    /// (`[controls]`). Empty while the game knows none.
    pub pad_sets: Vec<PadSet>,
    /// The set in force (`PadSet::id`): the combat mode's on, else Jedi
    /// Academy's.
    pub pad_set: String,
    /// The set the controller menu shows, picked on its switch
    /// (`key_mapping::PAD_SET_VIEW`); empty for the one in force. The menu opening
    /// forgets it.
    pub pad_set_view: String,
    /// Each pad button's name as the pad played with last names it
    /// (`South` as `A` or `Cross`), and that pad's kind as its icons are
    /// named (`xbox`, `playstation`, `ps4`, `nintendo`, `deck`, `steam`;
    /// `icons`). The kind is the one the controller type setting chooses
    /// (`screens::options::PAD_TYPE`), else the pad's own.
    pub pad_names: Vec<(String, String)>,
    pub pad_kind: String,
    /// The kind the pad played with last says it is, whatever the
    /// controller type setting chooses (`icons::Kind::key`; `xbox` until a
    /// pad plays, and where a pad says nothing of itself). The Layout page
    /// names it while the setting is Automatic.
    pub pad_detected: String,
    /// The controller preset the pad's bindings match (`default`,
    /// `quick_saber_style`; `key_mapping::PAD_PRESETS`), or the saved custom
    /// preset they match (`custom_1`), or empty when they match none.
    pub pad_preset: String,
    /// Every preset the pad's bindings match, by its settings name, built-in
    /// ones first and then saved ones in their slots' order. `pad_preset`
    /// is the first. Two presets hold the same bindings when the player
    /// saved the bindings of a built-in preset, or saved the same bindings
    /// into two slots.
    pub pad_matched: Vec<String>,
    /// The controller preset the bindings in use come from: the one they
    /// match, else the one they last matched before a binding was
    /// changed, else Default. The presets screen shows the bindings in use
    /// on this preset's page while they match none.
    pub pad_base: String,
    /// Each controller preset by its settings name, in the presets screen's
    /// order, with the rows `pad_keys` would hold with that preset applied
    /// (`screens::pad_presets`).
    pub pad_presets: Vec<(String, Vec<KeyRow>)>,
    /// The rows of each custom preset the player saved, in order: the
    /// first is Custom #1 (`key_mapping::custom_name`).
    pub pad_customs: Vec<Vec<KeyRow>>,
    /// The Custom bindings kept aside, with the preset they come from: the
    /// bindings that matched no preset when another was applied, which
    /// the Layout tab lists first to apply again (`pad_presets::Page::Yours`).
    pub pad_yours: Option<(String, Vec<KeyRow>)>,
    /// The name the player gave each custom preset's slot, in order, empty
    /// where it has none and is shown by its slot's name ("Preset #2",
    /// `key_mapping::custom_title`).
    pub pad_custom_names: Vec<String>,
    /// The controller's bindings match no preset and are not as they were
    /// when the controller menu opened, or were last saved or applied: they
    /// were changed in this visit and are saved in no preset.
    pub pad_unsaved: bool,
    /// The preset whose page the Layout tab shows (`key_mapping::PAD_PAGE`),
    /// by its settings name, which the Bindings tab shows too: empty while
    /// the Layout tab has not been stepped this visit, or shows an empty
    /// slot.
    pub pad_page: String,
    /// The controller menu's last save, as a count of the saves this visit
    /// (each tab notes a new one, `pad_presets::SavedNote`), how it saved
    /// and the custom preset it saved into (`custom_1`).
    pub pad_saved: Option<(u32, PadSaved, String)>,
    /// The bindings screens show the "Guns" bindings (`key_mapping::
    /// GUN_VIEW`): the switch `[ Any weapon | Guns ]` on the Layout
    /// tab's picker, the Bindings list and Mouse and Keyboard's list.
    pub gun_view: bool,
    /// This is a copy of the view with every binding row's "Guns"
    /// binding in its place (`key_mapping::gun_vm`): the screens edit the
    /// "Guns" settings through it. Never set by the game.
    #[serde(skip)]
    pub gun_layer: bool,
    /// The player plays with a pad (last touched it, not a key or the
    /// mouse): the key mapping opens on the controller's tab.
    pub pad_playing: bool,
    /// The window's modes and sizes this screen offers.
    pub displays: Vec<DisplayChoice>,
    /// The anti-aliasing choices (`display.msaa`'s values) this machine
    /// offers; none known: all of them.
    pub antialias: Vec<String>,
    /// Shadows at Ultra is offered: the graphics card can trace rays
    /// (`display.shadows`).
    pub ultra_shadows: bool,
    /// Volumetrics at Ultra is offered: the graphics card can trace rays,
    /// and the area has a fog grid from its look file, which is the only
    /// thing Ultra draws differently (`display.volumetrics`).
    pub ultra_volumetrics: bool,
    /// Lighting at Enhanced Lightmaps is offered: a lighting download is
    /// installed for the game being played (`display.lighting`).
    pub baked_lighting: bool,
    /// FSR failed in this run, so the game draws with kjk's own upscaler
    /// instead. The anti-aliasing row says so beside each FSR choice.
    pub fsr_failed: bool,
    /// This build and graphics card support FSR 3.1 frame generation.
    pub frame_gen_available: bool,
    /// FSR 3.1 frame generation failed in this run and fell back to normal
    /// presentation.
    pub frame_gen_failed: bool,
    /// What the area being played has of what some graphics settings show
    /// on, for the graphics menu's descriptions. None outside play.
    pub area_has: Option<AreaHas>,
    /// The seconds left before a graphics change that slowed the game down
    /// goes back, while the game asks whether to keep it. None otherwise.
    pub keep_graphics: Option<f32>,
    /// The last graphics change went back, because it slowed the game down
    /// and the player did not keep it. The graphics menu says so until the
    /// next change.
    pub graphics_reverted: bool,
    /// The box asks, or last asked, about a new window mode or resolution
    /// rather than a change that slowed the game down.
    pub keep_display: bool,
    pub session: SessionView,
    /// The saved games found, the latest first.
    pub saves: Vec<SaveView>,
    /// The screens of the UI catalogue and their stories, for the catalogue's
    /// own list (`screens::catalogue_list`).
    pub catalogue: Vec<CatalogueScreen>,
    /// A new game's row: the module it starts in and that area's name.
    pub new_game: SaveView,
    /// The screenshot taken as the screens opened in play, as a texture
    /// (`assets::PICTURE_PREFIX`): what a save made now keeps. None while
    /// no screen is open, or when none was taken.
    pub shot_now: Option<String>,
    /// The campaigns a new game may begin: the games installed, K1's first
    /// (both: the menu asks which, `screens::campaign`).
    #[serde(with = "games")]
    pub campaigns: Vec<vfs::Game>,
    /// In play, what a save made now would be (its name the area's, no id
    /// or time yet); none where this player cannot save (a guest).
    pub here: Option<SaveView>,
    /// A save may be loaded during play: alone, or as the host, for
    /// everyone (a guest cannot).
    pub load_in_play: bool,
    pub chargen: Option<ChargenView>,
    /// The journal's quests, the latest updated first.
    pub journal: Vec<QuestView>,
    pub store: Option<StoreView>,
    /// The items the upgrade bench lists, shared with the game as
    /// `CharacterView::owned` is. The game fills them while a bench is open.
    #[serde(with = "arc_slice")]
    pub upgrades: Arc<[UpgradeItem]>,
    /// TSL's workbench a script opened, while it is open.
    pub workbench: Option<WorkbenchView>,
    pub levelup: Option<LevelUpView>,
    /// In play: the HUD's.
    pub hud: Option<HudView>,
    pub computer: Option<ComputerView>,
    /// The Debug Mode character page, while it is open
    /// (`screens::debug_character`).
    #[serde(skip)]
    pub debug_character: Option<DebugCharacterView>,
    /// A computer's conversation is on a camera feed (`screens::feed`).
    pub camera_feed: bool,
    /// What the player looks at, for the HUD's target block.
    pub target: Option<TargetView>,
    /// The reticle of the enemy targeted before, fading out where it last
    /// stood (`TargetReticle::faded`), while the new target's fades in or
    /// there is no target: an enemy's Vanilla reticle, as the target glow
    /// fades (`game::target_view::ReticleFade`).
    pub reticle_fading: Option<TargetReticle>,
    /// The area the door or exit the player faces leads to, as the
    /// game names it (`screens::transition`).
    pub transition: Option<Vec<u8>>,
    /// The crosshair shows (the game in play, its camera behind).
    pub crosshair: bool,
    /// The crosshair is hidden: the Reticle page's option for what the
    /// character uses is off (`draw::RETICLES`). A blaster's reticle is
    /// hidden with it. A landed shot's mark and the targeted blocks' arcs
    /// show as ever.
    pub dot_hidden: bool,
    /// With a blaster in hand, the crosshair is its reticle in place of
    /// the dot (`screens::hud::reticle`).
    pub reticle: Option<ReticleView>,
    /// The player's character has a melee weapon readied (a lightsaber, a
    /// sword, a stun baton or bare fists) and the Reticle page's "Reticle
    /// using melee" is off. The crosshair's dot is not drawn then.
    pub melee_out: bool,
    /// The mark a landed own blaster shot flashes about the crosshair, and
    /// how long ago it came (ms; `screens::hud::hitmarker`).
    pub hitmark: Option<(crate::screens::hud::HitMark, f32)>,
    /// The arcs of targeted blocks around the centre of the screen, while
    /// the player blocks with them on (`screens::hud::block_arcs`).
    pub block_reticle: Option<BlockReticleView>,
    /// The perfect block mark is on for the body the player controls. While
    /// the arcs of targeted blocks are drawn, they show it
    /// (`BlockReticleView::marked`). Otherwise a ring around the centre of
    /// the screen shows it (`screens::hud::perfect_ring`).
    pub perfect_mark: bool,
    /// A controller's long hold under way in play (`game::pad::LongHold`):
    /// a ring fills round its button under the middle of the screen
    /// (`hud_layer::long_hold`).
    pub long_hold: Option<LongHoldView>,
    /// While the seat watches (spectating, no body of its own or down), how
    /// to switch whom the camera follows, at the bottom of the screen
    /// (`hud_layer::FOLLOW_DOWN`). Never in ordinary play.
    pub follow_prompt: Option<FollowPromptView>,
    /// A bark in play (`screens::bark`).
    pub bark: Option<BarkView>,
    /// Words floating over creatures in play (`screens::floaty`).
    pub floaties: Vec<FloatyView>,
    /// The duel bars over saber users' heads, with the option on
    /// (`screens::floaty::bars`).
    pub overhead: Vec<OverheadView>,
    /// The floors stage's line at the top of the window
    /// (`screens::arena_line::line`).
    pub arena: Option<Vec<u8>>,
    /// The combat arena's panel of keys under the minimap, in the arena
    /// (`screens::arena_panel`).
    pub arena_panel: Option<ArenaPanelView>,
    /// The console, while it is open (`screens::console`).
    #[serde(skip)]
    pub console: Option<ConsoleView>,
    /// The power wheel, while it is open (`screens::wheel`).
    pub wheel: Option<WheelView>,
    /// The action bar setup screen's view, while that screen is open.
    pub bar_setup: Option<BarSetupView>,
    /// The status summaries up at the right edge, oldest first
    /// (`screens::status_summary`).
    pub summaries: Vec<SummaryView>,
    /// The cinematic conversation this player is in.
    pub dialog: Option<DialogView>,
    /// The guests asking the host in (R5), on the host's card whether it
    /// talks or walks (`screens::dialog::Dialog::card`); none elsewhere.
    pub requests: Option<RequestsView>,
    /// A break and a ready check (P10, P16).
    pub calls: CallsView,
    /// The galaxy map a script showed (`screens::galaxy_map`).
    pub galaxy: Option<GalaxyView>,
    /// The party table the host last told this player
    /// (`screens::party`).
    pub party_selection: Option<PartySelectionView>,
    /// The co-op lobby this player is in (`screens::lobby`).
    pub lobby: Option<LobbyView>,
    /// The credits, a block of names each (`credits.2da`)
    /// (`screens::credits`).
    pub credits: Vec<Vec<u8>>,
    /// The pazaak match under way (`screens::pazaak`).
    pub pazaak: Option<PazaakView>,
    /// The pages of the message box a script last showed this player
    /// (`screens::message::Pages`): a tutorial window's
    /// (`ShowTutorialWindow`), a datapad's words (`DisplayDatapad`).
    pub pages: Vec<Vec<u8>>,
    /// Declarative UI data bus (`core.*` and `mod:<mod_id>:<key>`).
    #[serde(default, skip_serializing_if = "crate::bus::UiDataBus::is_empty")]
    pub bus: crate::bus::UiDataBus,
    /// The combat modes and mod settings the Combat Mode options page
    /// offers (`screens::combat_options`).
    #[serde(default, skip_serializing_if = "CombatOptionsView::is_empty")]
    pub combat: CombatOptionsView,
    /// The pages are a datapad's words (`DisplayDatapad`): they show in
    /// KOTOR 2's datapad box, not its message box.
    pub pages_datapad: bool,
    /// Projected 3D world-space markers emitted by `[view_wasm]` mods
    /// (View ABI v2, projected in `PostUpdate` before `ui_view::Floated`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub world_markers: Vec<WorldMarkerView>,
    /// The in-game screens, by name, that a game built on kjk leaves out
    /// (`kjk_game::ui_view::InGameScreens`). No screen's button, tab or key
    /// opens or switches to one of them (`ViewModel::shut`), and the bar
    /// at the top of the in-game screens and the HUD show no button for
    /// them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shut_screens: Vec<String>,
}

impl ViewModel {
    /// Whether the screen `name` is one that a game built on kjk leaves
    /// out (`shut_screens`). A name with words after a colon
    /// (`inventory:7`) counts as the screen before the colon.
    pub fn shut(&self, name: &str) -> bool {
        let name = name.split(':').next().unwrap_or(name);
        self.shut_screens.iter().any(|shut| shut == name)
    }
}

/// One projected screen-space marker emitted by a `[view_wasm]` mod.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WorldMarkerView {
    pub id: u32,
    /// Normalized screen coordinates `[x, y]` in `0..1` (top-left origin).
    pub screen: [f32; 2],
    pub color: [f32; 4],
    pub size_px: f32,
    /// Visual style (`0` = reticle, `1` = diamond, `2` = corner brackets).
    pub style: u32,
}

/// A blaster's crosshair as play shows it: the gun's shape, the spread the
/// next shot may stray by and the camera's vertical field of view (both
/// degrees), from which the reticle's gap is drawn (`hud::gap_px`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReticleView {
    pub family: crate::screens::hud::Family,
    pub cone: f32,
    pub fov: f32,
}

/// A side of an enemy as the player sees it: the side a swing comes from,
/// or the side of the enemy that the crosshair is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
    Above,
}

/// The swing of the threat, the enemy whose blow will arrive first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Swing {
    /// The swing comes from this side.
    Side(Side),
    /// The swing has no side, so a perfect block needs no aim against it.
    Any,
}

/// What the HUD draws around the centre of the screen while the player
/// blocks with targeted blocks on (`screens::hud::block_arcs`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BlockReticleView {
    /// The direction of the player's last camera turn, in degrees clockwise
    /// from straight up, from 0 up to 360. A turn up is 0, to the right 90,
    /// down 180 and to the left 270. None: the camera has not turned since
    /// the player raised the guard.
    pub aim: Option<f32>,
    /// The side the last camera turn points toward, by the block rule.
    /// None: no turn, or a turn down.
    pub turned: Option<Side>,
    /// The threat's swing. None: no swing is under way.
    pub swing: Option<Swing>,
    /// The perfect block mark is on. The arcs are drawn in the confirm
    /// colour and one pixel thicker.
    pub marked: bool,
    /// The block button is down, but the body cannot guard for a moment, as
    /// in the knockaway after a perfect block. The swing arcs are drawn dim,
    /// with no red or green verdict.
    pub unguarded: bool,
}

/// The words of `known` that are `word`, for a reader of a field of
/// `CodeWords`. `what` says what such words are, for the error.
fn code_words<E: serde::de::Error>(
    word: &str,
    known: &[CodeWords],
    what: &str,
) -> Result<CodeWords, E> {
    (known.iter().copied())
        .find(|known| *known == word)
        .ok_or_else(|| E::custom(format!("{word:?}: not {what}")))
}

/// The HUD's status icons (`HudView::lit`) as their tags, read back as the
/// HUD's own tags (`screens::hud::STATUS`).
mod status_icons {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(words: &[&'static str], to: S) -> Result<S::Ok, S::Error> {
        words.serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<&'static str>, D::Error> {
        (Vec::<String>::deserialize(from)?.iter())
            .map(|word| {
                super::code_words(
                    word,
                    &crate::screens::hud::STATUS,
                    "a status icon of the HUD",
                )
            })
            .collect()
    }
}

/// Why a host's answer waits (`RequestsView::waiting`) as its words, read
/// back as kjk's own words (`strings::ANSWER_AFTER_READY` and the others).
mod answer_wait {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    const KNOWN: [&str; 4] = [
        crate::strings::ANSWER_AFTER_READY,
        crate::strings::ANSWER_WHEN_UP,
        crate::strings::ANSWER_AFTER_COMBAT,
        crate::strings::ANSWER_AFTER_TALK,
    ];

    pub fn serialize<S: Serializer>(word: &Option<&'static str>, to: S) -> Result<S::Ok, S::Error> {
        word.serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Option<&'static str>, D::Error> {
        (Option::<String>::deserialize(from)?)
            .map(|word| super::code_words(&word, &KNOWN, "why an answer waits"))
            .transpose()
    }
}

/// A game as its key (`k1`, `tsl`, `vfs::Game::key`).
pub(crate) mod game {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(game: &vfs::Game, to: S) -> Result<S::Ok, S::Error> {
        game.key().serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<vfs::Game, D::Error> {
        super::games::game(&String::deserialize(from)?)
    }
}

/// A game as its key (`k1`, `tsl`, `vfs::Game::key`).
mod some_game {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(game: &Option<vfs::Game>, to: S) -> Result<S::Ok, S::Error> {
        game.map(vfs::Game::key).serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<vfs::Game>, D::Error> {
        Option::<String>::deserialize(from)?
            .map(|key| super::games::game(&key))
            .transpose()
    }
}

/// Games as their keys (`k1`, `tsl`, `vfs::Game::key`).
mod games {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn game<E: serde::de::Error>(key: &str) -> Result<vfs::Game, E> {
        vfs::Game::from_key(key).ok_or_else(|| E::custom(format!("{key}: not a game's key")))
    }

    pub fn serialize<S: Serializer>(games: &[vfs::Game], to: S) -> Result<S::Ok, S::Error> {
        let keys: Vec<&str> = games.iter().map(|game| game.key()).collect();
        keys.serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<vfs::Game>, D::Error> {
        (Vec::<String>::deserialize(from)?.iter())
            .map(|key| game(key))
            .collect()
    }
}

/// Serializes an `Arc<T>` by value so `serde` needs no `rc` feature.
mod arc_value {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(
        value: &Arc<T>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        value.as_ref().serialize(to)
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Arc<T>, D::Error> {
        T::deserialize(from).map(Arc::new)
    }
}

/// Serializes an `Arc<[T]>` as a sequence so `serde` needs no `rc` feature.
mod arc_slice {
    use std::sync::Arc;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(
        values: &Arc<[T]>,
        to: S,
    ) -> Result<S::Ok, S::Error> {
        values.as_ref().serialize(to)
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Arc<[T]>, D::Error> {
        Vec::<T>::deserialize(from).map(Arc::from)
    }
}
