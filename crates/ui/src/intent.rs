//! What screens ask of the game. Opening and closing screens the stack
//! does itself; the rest leaves the UI.

/// The port a hosted game listens on unless told otherwise.
pub const DEFAULT_PORT: u16 = 29170;
/// The module a new game of `game` starts in: K1 the Endar Spire's first,
/// TSL the Ebon Hawk's (the executable's choice: reone's
/// end of character generation, xoreos's start of it).
pub const fn new_game_module(game: vfs::Game) -> &'static str {
    match game {
        vfs::Game::Kotor2 => "001ebo",
        _ => "end_m01aa",
    }
}

/// The character made in character creation (`classes.2da` row, sex,
/// portrait texture, scores, skill ranks, name, feats picked: `feat.2da`
/// rows, none for the game's picks).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CharacterDesc {
    pub class: u8,
    pub female: bool,
    pub portrait: String,
    pub abilities: [u8; 6],
    pub skills: [u8; 8],
    pub name: String,
    /// A save from before feats were picked has none: the game's.
    #[serde(default)]
    pub feats: Vec<u16>,
    /// A number given to the character as its new game starts, the same in
    /// every save of that game. The save screens group the saves by
    /// character with it (`saves::character_key`). A character made before
    /// kjk gave out these numbers has none, and is told apart by the rest
    /// of what was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
}

/// Start a game, join one, or leave one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionIntent {
    /// A new game (no save) or a save, played alone, as the character
    /// made (none: the default one); a new game of `campaign` (none: K1's;
    /// a save's module names its own).
    Solo {
        save: Option<String>,
        character: Option<CharacterDesc>,
        campaign: Option<vfs::Game>,
    },
    /// The same, with room for `seats` players on `port`.
    Host {
        save: Option<String>,
        seats: u8,
        port: u16,
        character: Option<CharacterDesc>,
        campaign: Option<vfs::Game>,
    },
    /// Someone's game at `address` (`host` or `host:port`), as `name`.
    Join { address: String, name: String },
    /// The save `save`'s story restored, played alone: the last rung of a
    /// load the save itself cannot make (`saves::Story::restore`); the save
    /// is not written over.
    Restore { save: String },
    /// The combat sandbox (the game's `SANDBOX` stage: the arena's Jedi,
    /// keys and panel in a partly lit KOTOR hall), played alone; the main
    /// menu options' Debug button.
    Sandbox,
    /// The space stage, whose ships fly to other planets and star systems, played alone or with
    /// room for other players (`is_hosted`). The main menu options' Space button plays it alone.
    Space { is_hosted: bool },
    /// A new game in `module`, played alone with the quick character,
    /// arriving at `arrival` (its entry without): the console's `warp` at
    /// the main menu.
    Warp {
        module: String,
        arrival: Option<String>,
    },
    /// Back to the main menu.
    ToMenu,
}

/// Something the host decides: about a container by its index among the
/// module's objects, a trade with a store (by object ids), what a party
/// member wears (an item by object id, in a slot), or the
/// character taking a level (its class, the ability raised, the ranks
/// added by skill), or the party a script's selection screen asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GameAction {
    Open(u32),
    Close(u32),
    /// An item taken from a container: its whole stack (`count` none), or
    /// `count` of it.
    Take {
        container: u32,
        item: u32,
        count: Option<u16>,
    },
    TakeAll(u32),
    /// One of the party's items put in a container (its give mode), its
    /// whole stack or `count` of it.
    Put {
        container: u32,
        item: u32,
        count: Option<u16>,
    },
    Buy {
        store: u32,
        item: u32,
    },
    Sell {
        store: u32,
        item: u32,
    },
    Leave(u32),
    /// Wear an item the party carries (by object id) in a slot, on party
    /// member `who`: the player's own character, or one the host dresses.
    Equip {
        who: u32,
        item: u32,
        slot: u8,
    },
    /// Take off what party member `who` wears in a slot.
    Unequip {
        who: u32,
        slot: u8,
    },
    /// Exchange party member `who`'s weapon sets (TSL's second set, in both
    /// games), by the same rule.
    SwitchWeapons {
        who: u32,
    },
    /// Set the AI style (`NPC_AISTYLE_*`) of companion `who`. The
    /// Character Sheet's AI Style button sends it.
    AiStyle {
        who: u32,
        style: u8,
    },
    /// Party member `who` uses an item the party carries (by object id) on
    /// itself, by the same rule.
    UseItem {
        who: u32,
        item: u32,
    },
    /// The upgrade bench's Assemble: the changes its visit made to `item`,
    /// made together.
    Assemble {
        item: u32,
        changes: Vec<Fitting>,
    },
    /// At the workbench (`bench`), break one of `item` (one the party
    /// carries) down.
    Breakdown {
        bench: BenchDesc,
        item: u32,
    },
    /// At the workbench, make the item of row `row` of its table.
    Create {
        bench: BenchDesc,
        row: u16,
    },
    /// Party member `who` takes a level: the player's own character, or
    /// one the host dresses.
    LevelUp {
        who: u32,
        class: u8,
        ability: Option<u8>,
        skills: [u8; 8],
        /// Feats and powers picked (`feat.2da`, `spells.2da` rows); those
        /// left unpicked the game's.
        feats: Vec<u16>,
        powers: Vec<u16>,
    },
    /// The party selection screen closed: the companions picked
    /// (`NPC_*`, `u8::MAX` for none).
    ChooseParty(Option<[u8; 2]>),
    /// The party screen opened in play: the host tells the party table.
    ShowParty,
    /// An in-game screen opened (the menu's pages, the party screen): the
    /// host runs the game's screen script (`k_sup_guiopen`).
    ScreenOpened,
    /// The upgrade bench a script showed closed: the host runs what that
    /// script deferred after showing it (`sim::action::Action::ScreenClosed`).
    ScreenClosed,
    /// The in-game page shown now (`SUBSCREEN_ID_*`, 0 as they close): the
    /// host runs the game's screen-change script (`k_pend_screenchg`).
    SubScreen(u8),
    /// The map page's return to the Ebon Hawk, its question answered yes:
    /// the host runs the game's transit script (`k_sup_gohawk`).
    ReturnToShip,
    /// The galaxy map's Accept: travel to a planet (`planetary.2da` row).
    Travel(u8),
    /// The galaxy map's Accept on a site that a mod added: travel there. It is
    /// the id of the site's record.
    TravelTo(String),
    /// Call a break (P10).
    Break,
    /// End the break.
    Resume,
    /// A move at the pazaak table.
    Pazaak(PazaakMove),
    /// Stop watching another player's pazaak table (R9a: its Leave).
    StopWatching,
    /// A change to the action bar of party member `who`
    /// (`sim::action::Action::Bar`).
    Bar {
        who: u32,
        edit: BarEdit,
    },
    /// A declared sim mod action input pressed from a bound UI control
    /// (`on_press = "<sim_mod_id>:<input_id>"`).
    ModInput {
        mod_id: String,
        input_id: String,
    },
    /// What the player does on the screen of a mod that is open
    /// (`screens::mod_screen`).
    Screen(ScreenAct),
    /// An order from the screen for a vehicle (`screens::vehicle`).
    Vehicle(VehicleAct),
    /// An event for the view mods, as a HUD control with `on_press =
    /// "view:<input_id>:<arg>"` sends it.
    ViewEvent {
        input_id: String,
        arg: i32,
    },
}

/// An order that a player gives on the screen for a vehicle (`sim::action::CraftOrder`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VehicleAct {
    /// One ship of the own squad gets the order, or all of them when `ship` is `None`.
    Squad {
        ship: Option<u32>,
        order: SquadOrder,
    },
    /// The companion `who` takes the seat, or gets out when there is none. A seat is named by
    /// the number that the game gave it (`vm::VehicleSeatView::id`).
    Crew { who: u32, seat: Option<u64> },
    /// The workshop puts the part into the place, or takes the old one out when there is none.
    Part { place: u64, part: Option<u64> },
}

/// What the ships of a squad do (`sim::action::WingOrder`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SquadOrder {
    /// They attack the enemy that the pilot of the first ship aims at.
    Attack,
    /// Each of them picks its own enemies.
    Free,
    Follow,
    Hold,
}

/// What a player does on the screen of a mod (`sim::action::ScreenUse`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenAct {
    /// The screen shows a table and wants `rows` rows of it from `first` on.
    Ask {
        table: String,
        first: u32,
        rows: u16,
    },
    /// The player pressed a control. `row` is the table and the key of the
    /// row that is chosen.
    Press {
        control: String,
        row: Option<(String, i64)>,
        number: i32,
    },
}

/// What a slot of the action bar can hold, as the setup screen names it to
/// the game (`sim::combat::bar::Content`). An item kind and a feat attack
/// line are named by their place in the game's own lists of them
/// (`Shelf::ALL`, `FeatLine::ALL`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BarContent {
    /// A Force power, by its `spells.2da` row.
    Power(u16),
    Item(u8),
    Mine,
    Feat(u8),
    Stealth,
    /// A device the party carries, by the `spells.2da` row it casts.
    Device(u16),
}

/// One change to an action bar (`sim::action::BarEdit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarEdit {
    /// Puts `content` in `slot`. If `content` is already on the bar, the two
    /// slots swap their contents.
    Put { slot: u8, content: BarContent },
    /// Empties `slot`.
    Clear { slot: u8 },
    /// Hides the power of `spells.2da` row `row` from the power wheel, or
    /// shows it again.
    Hide { row: u16, hide: bool },
}

/// One change an upgrade bench's visit makes (`sim::action::Fitting`): an
/// upgrade the party carries (by object id) fitted, the one of
/// `upgrade.2da` row (TSL's: slot) `replace` taken out for it; or the
/// upgrade of a row (a slot) taken out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fitting {
    In { upgrade: u32, replace: Option<u8> },
    Out(u8),
}

/// The workbench a script opened (`sim::action::Workbench`): its item
/// creation table, the lab station's or not, and the party member whose
/// skills it uses.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BenchDesc {
    pub list: String,
    pub lab: bool,
    pub maker: u32,
}

/// A move at the pazaak table (`sim::pazaak::Move`), cards by number (the
/// item's `ModelVariation`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PazaakMove {
    Wager(i32),
    Quit,
    Deck([u8; 10]),
    Play { slot: u8, minus: bool, two: bool },
    EndTurn,
    Stand,
    Forfeit,
}

/// An interface sound, by its `guisounds.2da` row's label (the game reads
/// the row's `soundresref`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GuiSound {
    /// A button or a list's row clicked or activated.
    Clicked,
    /// The focus or the pointer come to a control, or a list's cursor to
    /// a row.
    Entered,
    /// A check box clicked.
    Check,
    /// An in-game screen over the world opened, and the last one closed.
    PanelAdded,
    PanelRemoved,
    /// An item bought, worn, and sold or taken off.
    InventoryAdd,
    InventorySelect,
    InventoryDrop,
    /// A party member may take a level.
    LevelUp,
    /// The upgrade bench's Assemble: both games give that button this
    /// sound in place of the default click.
    Upgrade,
    /// Clicking a world target or queueing a target/action-bar ability
    /// (`guisounds.2da` row 6 `Action_Menu_Use`, `gui_actuse`).
    ActionMenuUse,
    /// Cycling a target or action-bar column (`guisounds.2da` row 7
    /// `Action_Menu_Scroll`, `gui_actscroll`).
    ActionMenuScroll,
}

impl GuiSound {
    pub const fn label(self) -> &'static str {
        match self {
            GuiSound::Clicked => "Clicked_Default",
            GuiSound::Entered => "Entered_Default",
            GuiSound::Check => "Checkbox_Check",
            GuiSound::PanelAdded => "Fullscreen_Panel_Added",
            GuiSound::PanelRemoved => "Fullscreen_Panel_Removed",
            GuiSound::InventoryAdd => "Inventory_Add",
            GuiSound::InventorySelect => "Inventory_Select",
            GuiSound::InventoryDrop => "Inventory_Drop",
            GuiSound::LevelUp => "Level_Up_Notify",
            GuiSound::Upgrade => "Upgrade",
            GuiSound::ActionMenuUse => "Action_Menu_Use",
            GuiSound::ActionMenuScroll => "Action_Menu_Scroll",
        }
    }
}

/// What a player does in the co-op lobby. The host's game decides each one.
/// What a player chooses in the lobby: the main character (the story's
/// character, whose player answers its dialogue), or the companion with
/// this party number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LobbyPick {
    Hero,
    Companion(u8),
}

/// A guest's game sends `Choose` and `Ready` to the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LobbyIntent {
    /// A player chooses the main character or a companion. A choice of a
    /// character another player plays asks to swap with them.
    Choose(LobbyPick),
    /// The host puts the companion with this party number in a free
    /// companion place, or takes it out again.
    Fill(u8),
    /// A guest sets their Ready mark.
    Ready(bool),
    /// The host chooses the saber rules, by their settings value.
    SaberRules(String),
    /// The host chooses the collision, by its settings value.
    Collision(String),
    /// The host turns "Show chosen replies" on or off.
    ShowReplies(bool),
    /// The host sets who may use console commands that change the game,
    /// by its settings value (`screens::options::CHEAT_RULES`).
    Cheats(String),
    /// The host goes back to the list of saves.
    ChangeSave,
    /// The host opens Steam's invite dialog.
    Invite,
    /// The host starts the game.
    Start,
    /// The player leaves the lobby.
    Leave,
}

/// The character of a guest in a game whose guests play characters of their own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestCharacter {
    /// Character creation made it.
    Made(CharacterDesc),
    /// The main character of the player's own save with this id.
    Saved(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Play an interface sound (the stack hands it to the game in
    /// `Frame::sounds`).
    Sound(GuiSound),
    /// Open the named screen over the current one.
    Open(&'static str),
    /// Close the top screen.
    Close,
    /// Make a bug report with the player's note (`report`).
    Report(String),
    /// Open the named screen for something (`key_entry` for `forward`).
    OpenFor(&'static str, String),
    /// Close the top screen for the named one (the menu bar's tabs).
    Swap(&'static str),
    /// Close every screen.
    CloseAll,
    /// What the player chose in this visit to the menus, kept until the
    /// last screen closes (`screen::Visit`).
    Remember(crate::screen::Remembered),
    Session(SessionIntent),
    /// Something a player did in the co-op lobby (`screens::lobby`).
    Lobby(LobbyIntent),
    /// A guest chose the character to play in the running game.
    Character(GuestCharacter),
    /// The screens read `game`'s data from now on (the menu's New Game of
    /// one campaign: its character creation's tables and art).
    Campaign(vfs::Game),
    Game(GameAction),
    /// A setting changed: its key and value.
    Setting(String, String),
    /// The player's answer to "Keep these settings?" after a graphics
    /// change slowed the game down (`screens::keep_settings::KeepSettings`):
    /// true keeps the change, false puts the settings back.
    KeepGraphics(bool),
    /// Show the party's nth member on the in-game pages (`ViewModel::party`).
    View(usize),
    /// A conversation's answer: the nth reply offered (from 0), or none to
    /// end the line where it may be skipped.
    Answer(Option<u8>),
    /// Leave the conversation (R6: its Leave row).
    Leave,
    /// The Debug Mode character page's row `row` (from 0) stepped down
    /// (`back`) or up.
    DebugStep {
        row: u8,
        back: bool,
    },
    /// The Debug Mode character page's Restore button.
    DebugRestore,
    /// Save the game as `name`, over the save `slot` (its id) or as a new
    /// one.
    Save {
        slot: Option<String>,
        name: String,
    },
    /// Delete the save with this id.
    DeleteSave(String),
    /// Bookmark the save with this id (true), or take its bookmark away.
    BookmarkSave(String, bool),
    /// Give the save with this id (the first) this name (the second).
    RenameSave(String, String),
    /// The party fallen (I30 P13): the host loads its latest save, for
    /// every seat.
    ReloadLatest,
    /// The catalogue's list picked a story: its screen module and its name.
    OpenStory(String, String),
    /// Leave the program.
    Quit,
}
