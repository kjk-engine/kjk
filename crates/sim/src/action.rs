//! What a player asks of the world beside moving and fighting: opening,
//! closing and emptying containers; buying from and selling to a store it
//! trades with; wearing what the party carries, on the seat's own
//! character or, for the host, a companion nobody plays; taking a level (its
//! picks); Security on a lock; closing the party selection screen; making
//! a companion the party's leader; playing a companion no player controls;
//! using an object (a door, a container, a
//! placeable, a creature); reviving a downed party member; using an item
//! (on itself, or a droid's on a foe); fitting an upgrade into an item and
//! taking one out; calling or ending a break; readiness for, or forcing, a
//! ready check; a move at the pazaak table; disarming or recovering a
//! trap; putting the weapon in hand away; the host's answer to a guest
//! asking it into a conversation; watching a pazaak match, or no longer;
//! breaking an item down and making one at TSL's workbench; an upgrade
//! bench's changes to an item, made together (its Assemble); exchanging
//! the weapon sets; quitting a TSL swoop race; changing a party member's
//! action bar, and choosing a feat attack from it.
//! Actions reach the authority as a seat's entries in a tick's input
//! (`TickInput::act`), in the order the seat sent them; the step applies
//! them after the players' moves and uses, each checked against the world
//! as it is then, but for the holster key, which the moves take before the
//! body moves.

use crate::combat::sheet::SheetSimExt as _;
use crate::wire::{DecodeError, Reader, Writer};
use sim_core::screens::MOST_SCREEN_NAME_BYTES;
pub use sim_world::craft::HelmSide;
pub use sim_world::travel::Goal;

/// A module object (a container) by its index in `ModuleData::objects`.
pub type ObjectIndex = u32;

/// Cell-qualified target reference for multi-cell actions (`PR 4.0b` / `H7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetRef {
    /// A globally unique entity [`crate::snapshot::SimId`].
    Entity(crate::snapshot::SimId),
    /// A module object index qualified by its owning [`crate::CellId`].
    Object {
        cell: crate::CellId,
        index: ObjectIndex,
    },
    /// A seat's avatar target (`target::AVATARS + seat`) qualified by cell.
    Avatar {
        cell: crate::CellId,
        seat: crate::input::Seat,
    },
}

impl TargetRef {
    /// Builds a cell-qualified [`TargetRef`] from a raw target number (handling
    /// both area object indices and `target::AVATARS + seat`).
    pub const fn from_object_index(cell: crate::CellId, index: ObjectIndex) -> Self {
        if index >= crate::target::AVATARS {
            let seat = (index - crate::target::AVATARS) as u8;
            Self::Avatar {
                cell,
                seat: crate::input::Seat(seat),
            }
        } else {
            Self::Object { cell, index }
        }
    }
}

/// Canonical multi-cell routing destination for an [`Action`] (`PR 4.0b` / `H7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ActionRoute {
    /// Execute inside the acting seat's current cell.
    SeatCell,
    /// Route to the explicit target cell (for cross-cell object/entity actions).
    TargetCell(crate::CellId),
    /// Execute at the universe coordinator barrier (Step 1 / Step 3).
    Universe,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Hold a container open (as using it does), from within reach.
    Open(ObjectIndex),
    /// Stop holding a container open.
    Close(ObjectIndex),
    /// Take an item (by script object id) out of an open container: its
    /// whole stack (`count` none, as KOTOR's container screen takes it), or
    /// `count` of it (kjk's number box).
    Take {
        container: ObjectIndex,
        item: u32,
        count: Option<u16>,
    },
    /// Take everything left in an open container.
    TakeAll(ObjectIndex),
    /// Put an item the party carries (by script object id) into an open
    /// container (KOTOR's container screen gives as well as takes: the
    /// Taris sewers' bait in the rancor's bone pile): its whole stack
    /// (`count` none, as KOTOR's give mode puts it), or `count` of it
    /// (kjk's number box).
    Put {
        container: ObjectIndex,
        item: u32,
        count: Option<u16>,
    },
    /// Buy one of an item in the stock of the store traded with (both by
    /// script object id).
    Buy { store: u32, item: u32 },
    /// Sell one of an item the party carries to the store traded with.
    Sell { store: u32, item: u32 },
    /// Stop trading with a store.
    Leave(u32),
    /// Wear one of an item the party carries (by script object id) in an
    /// `INVENTORY_SLOT_*`, on the seat's own character.
    Equip { item: u32, slot: u8 },
    /// Take off what the seat's character wears in a slot.
    Unequip(u8),
    /// Wear one of an item the party carries in an `INVENTORY_SLOT_*` on
    /// party member `who` (by object id): the seat's own character, or,
    /// for the host, a companion no seat plays (I30 P14).
    EquipOn { who: u32, item: u32, slot: u8 },
    /// Take off what party member `who` wears in a slot, by the same rule.
    UnequipFrom { who: u32, slot: u8 },
    /// Take a level with these picks (the level-up screen's).
    LevelUp(crate::levels::Choices),
    /// Party member `who` (by object id) takes a level with these picks, by
    /// the rule of `EquipOn`: the seat's own character, or, for the host, a
    /// companion no seat plays.
    LevelUpOn {
        who: u32,
        choices: crate::levels::Choices,
    },
    /// Security on a locked door or placeable within reach, with a
    /// security spike the party carries (by script object id) or none.
    Unlock {
        object: ObjectIndex,
        spike: Option<u32>,
    },
    /// Close the party selection screen a script showed, with the
    /// companions picked (`NPC_*` numbers, `u8::MAX` for none), or `None`
    /// for the party as it stands (the screen opens with it picked).
    ChooseParty(Option<[u8; 2]>),
    /// Show the party table (the party screen a player opened in play):
    /// the host answers with it (`notice::Screen::PartySelection`), a
    /// screen whose choice changes nothing.
    ShowParty,
    /// Make companion `NPC_*` the party's leader (KOTOR's portrait click),
    /// `u8::MAX` the player again. Its body stays the companion's mind's:
    /// the scripts see the leader (`GetPartyMemberByIndex(0)`).
    SetLeader(u8),
    /// Make party member `body` the party's leader (the HUD's portrait
    /// click, the leader key): a companion in the party by its creature,
    /// or the seat's own character, the player again. As `SetLeader`, the
    /// first seat's only.
    Lead(crate::snapshot::SimId),
    /// Play party member `body`, a companion no player controls (the HUD's
    /// portrait click, the leader key, for every seat but the first): the
    /// seat's choice is kept for it (`drivers::Kept`), so it drives that
    /// companion from this step, and the one it leaves goes back to its
    /// mind. Refused for a companion another seat drives or the first seat
    /// leads, and while the seat's body or the companion is in a
    /// conversation, a pazaak match or a store (`drivers::assign`).
    Play(crate::snapshot::SimId),
    /// Solo mode on or off (KOTOR's solo-mode button): the companions
    /// stand where they are rather than following the leader
    /// (`GetSoloMode`).
    Solo(bool),
    /// Travel to planet `planetary.2da` row on the galaxy map a script
    /// showed (`ShowGalaxyMap`): its travel script runs
    /// (`k_sup_galaxymap`), which asks `GetSelectedPlanet`.
    Travel(u8),
    /// Travel to a site of the star systems of mods, by the number of its
    /// record, from the galaxy map a script showed. The site's area is loaded,
    /// or its script runs (`space_api::records::MapEntryRecord`).
    TravelTo(sim_core::InternId),
    /// Use an object (KOTOR's click on it) with `verb`, from within the
    /// verb's reach and in sight (`world::uses`).
    Use { object: ObjectIndex, verb: Verb },
    /// Call a break: the world freezes for everyone (P10), unless the party
    /// is in combat.
    Break,
    /// End the break: its caller, or seat 0.
    Resume,
    /// Ready to go where the ready check proposes (P16).
    Ready,
    /// Seat 0: go now, ready or not, once the proposal has stood
    /// `party::FORCE_AFTER_MS`.
    Force,
    /// Revive this downed party member (the target block's Revive, sent as
    /// its hold begins): the seat's body revives it while it holds use
    /// (`world::falls`), if it is down, ahead and within reach.
    Revive(crate::snapshot::SimId),
    /// A move at the pazaak table a script opened (`PlayPazaak`): the first
    /// seat's (I30 P20), checked against the match as it stands.
    Pazaak(crate::pazaak::Move),
    /// Party member `who` (by the equipping rule's whose) uses item `item`
    /// (by script object id: one the party carries, or `who` wears) on
    /// `target` (`who` itself for the inventory's Use Item): the item's
    /// spell cast, one use taken (`script::items::State::use_item`).
    UseItem { who: u32, item: u32, target: u32 },
    /// Fit upgrade `upgrade` (an item the party carries, by script object
    /// id) into `item` (one the party carries, or a member wears whom the
    /// seat dresses), the fitted upgrade of `upgrade.2da` row `replace`
    /// taken out for it (`script::items::State::fit`).
    Fit {
        item: u32,
        upgrade: u32,
        replace: Option<u8>,
    },
    /// Take the upgrade of `upgrade.2da` row `row` out of `item`, back to
    /// the party, by the same rule.
    Unfit { item: u32, row: u8 },
    /// Disarm a trap the party detected, within reach (`world::traps`,
    /// Demolitions over 4.5 s).
    Disarm(ObjectIndex),
    /// Recover it: disarm it and keep its kit (10 harder).
    Recover(ObjectIndex),
    /// Set a mine the party carries on a locked door or placeable within
    /// reach, to blast its lock (TSL's; `world::traps`): the kit item the
    /// player chose, as TSL's menu lists each kit, else the one the sim
    /// picks (`traps::lock_kit`).
    Mine {
        object: ObjectIndex,
        kit: Option<u32>,
    },
    /// Bash a locked door or placeable (KOTOR's Bash, `target::Choice::Bash`;
    /// `world::locks::bash`). The seat's body drops what it was doing and
    /// attacks the object with what it has in hand. Once the body stands
    /// within reach, it strikes one blow a round until the object breaks.
    Bash(ObjectIndex),
    /// The draw or holster key, for the seat's body, or for the first seat
    /// the companion leading. It puts the weapon in hand away when it is out,
    /// until it attacks or changes weapons (`combat::Sheath::Holstered`). It
    /// draws the weapon when it is away (`combat::Sheath::Drawn`), until the
    /// key is pressed again, a conversation begins, the player restrict mode
    /// holds, or no player controls the body any more.
    Holster,
    /// The host's answer to a guest asking it into conversation `talk`
    /// (`docs/DIALOGUE.md`): join it (`accept`), or end it.
    /// The first seat's.
    Request { talk: u32, accept: bool },
    /// Watch the match body `player` plays (R9a), or, `u32::MAX`, stop
    /// watching: any seat's, its body free (`script::pazaak`).
    Watch { player: u32 },
    /// At the workbench (or the lab station, `bench.lab`) a script opened,
    /// break one of `item` (one the party carries) down into components
    /// (chemicals), by party member `bench.maker`'s Repair
    /// (`inventory::workshop`).
    Breakdown { bench: Workbench, item: u32 },
    /// Make the item of row `row` of the bench's table, of its components.
    Create { bench: Workbench, row: u16 },
    /// Exchange the weapon sets (the swap key) of the
    /// seat's body: its own character's, the companion leading's for the
    /// first seat (`script::items::State::switch_weapons`; in a fight it
    /// takes the round's second, `combat::SWAP_MS`).
    SwitchWeapons,
    /// Exchange party member `who`'s (the equip screen's swap button), by
    /// the equipping rule (`items::may_dress`).
    SwitchWeaponsOn { who: u32 },
    /// Fight in TSL's Form of `spells.2da` row `row` from now (the HUD's
    /// stance column, `combat::forms`): the seat's body's, one it knows; no
    /// action, no cost, in a fight too.
    Form(u16),
    /// The next feat attack of the weapon in the seat's body's `hand`
    /// (`combat::picks`); no action, no cost, in a fight too.
    NextFeat { hand: u8 },
    /// The kind of item of `spells.2da` row `row` picked for its key
    /// (`combat::picks`); no action, no cost, in a fight too. A grenade
    /// picked while the key is held drops the charge (`Pack::charge_off`).
    PickItem { row: u16 },
    /// The mine kit of `traps.2da` row `row` picked for the mine key, as
    /// both games' mine menu lists each kit the party carries
    /// (`Picks::mine`, `traps::chosen_kit`); no action, no cost, in a fight
    /// too. A row the party carries no kit of changes nothing.
    PickMine { row: u8 },
    /// A change to the action bar of party member `who` (`combat::bar`), by
    /// the equipping rule (`items::may_dress`). A content is put on the bar
    /// only when the character may put it there (`bar::assignable`).
    Bar { who: u32, edit: BarEdit },
    /// The feat attack `line` chosen for the weapon in the seat's body's
    /// `hand`, or turned off if it is the one in use (`Picks::set`). It
    /// takes no action and no time, in a fight too.
    Feat {
        hand: u8,
        line: crate::combat::bar::FeatLine,
    },
    /// Readies a grenade in the seat's body's hand, or puts it away
    /// (`combat::items::Readied`, `world::movement::ready_grenades`). It
    /// takes no action and no time, in a fight too.
    Grenade(GrenadeOrder),
    /// Cast power `row` (`spells.2da`) at `target` (by script object id),
    /// as KOTOR's power list does: the seat's body queues the cast as
    /// `ActionCastSpellAtObject` would, one it knows and can pay for when
    /// the cast begins (`script::Step::cast`). JA's force button
    /// (`Command::force`) casts only the powers JA has a shape for; this
    /// casts any (TSL's Breath Control against the Jekk'Jekk Tarr's gas).
    Cast { row: u16, target: u32 },
    /// The seat opened an in-game screen (the map, the inventory, the
    /// journal, …): the host runs `k_sup_guiopen`, as KOTOR does each time
    /// one opens, which sets the map page's return button
    /// (`SetReturnStrref`).
    ScreenOpened,
    /// The first seat closed the upgrade bench a script showed: what that
    /// script delayed after showing it runs from now on, as long after as
    /// it was asked for (`script::State::bench_closed`). Both games pause
    /// while their upgrade screen is up, so such a script's delays wait for
    /// it (a mod's workbench takes back the crystals left over only once
    /// the player has fitted one).
    ScreenClosed,
    /// The in-game page the seat shows now (`SUBSCREEN_ID_*`: 1 equipment
    /// to 8 messages; 0 as its in-game screens close): as one shows or the
    /// seat turns to another, the host runs `k_pend_screenchg`, as both
    /// games' `CGuiInGame` does, which reads it (`GetSubScreenID`).
    SubScreen(u8),
    /// The first seat's player, the map page's return button pressed and
    /// its question answered yes: the host runs `k_sup_gohawk` with no
    /// caller, as KOTOR's map page does, which takes the party to the Ebon
    /// Hawk and back (`script::presentation::transit_refused` first, as the
    /// page checked it).
    ReturnToShip,
    /// Quit the TSL swoop race playing (its pause screen's quit: the global
    /// `GBL_QUIT_SWOOP` set, which the race's heartbeat reads). The first
    /// seat's.
    Forfeit,
    /// An upgrade bench's Assemble: the changes its visit made to `item`
    /// (by the rule of `Fit`), made together, or none of them
    /// (`script::items::State::assemble`).
    Assemble { item: u32, changes: Vec<Fitting> },
    /// A combat arena's order (`world::arena`). It is carried out on an
    /// arena level, and on any other level when the cheat rule lets the
    /// seat cheat (`world::cheats`).
    Arena(ArenaOrder),
    /// A console order that changes the game (`world::cheats`). The cheat
    /// rule decides whether the seat may give it.
    Cheat(CheatOrder),
    /// Stance set `set` of the level's sets for character `whom`
    /// (`world::stances`). A seat picks for its own character, and the first
    /// seat also for any party member. Set 0 picks the character's table
    /// row's set. The pick is taken only under MDA in a level with stance
    /// sets. A taken pick waits for the character's weapon timer, as a
    /// queued style change does.
    PickStance {
        whom: crate::snapshot::SimId,
        set: u8,
    },
    /// The seat's player turned "Join nearby conversations" on or off. With
    /// it on, the seat's body joins a conversation of the first seat's own
    /// when it is free and near (`script::dialogue`). A player's game sends
    /// it each time it connects, because options are not part of a save.
    JoinTalks(bool),
    /// The seat's player opened (true) or closed (false) a screen of its
    /// own machine: a menu, the level-up screen or the workbench. While
    /// one is open the seat counts as busy and joins no conversation by
    /// standing near it.
    Screen(bool),
    /// A live co-op player's conversation pick (`Reply`, `Skip`, `Point`, or
    /// `Leave`) sent reliably as an action rather than via `Command::reply`.
    DialogPick(crate::script::dialogue::Pick),
    /// A mod action declared in `mod.toml` (`[inputs.<id>]`, kind = "action",
    /// Phase 2B.2). Delivered on the authority to the `ModAction` hooks of
    /// `mod_index` with `tag` and up to `MAX_MOD_ACTION_PAYLOAD` (64) bytes.
    Mod {
        mod_index: u16,
        tag: u16,
        payload: Vec<u8>,
    },
    /// The first seat's player turns the switchable `[sim]` mod at
    /// `mod_index` on (`active = true`) or off (PR 5.1). Turning one on turns
    /// off every other switchable mod that replaces one of the same stages.
    /// The sim ignores it from any other seat, and for a mod that is not a
    /// switchable `[sim]` mod. It runs while the party is paused too, in a
    /// step in which no time passes.
    SetModMode { mod_index: u16, active: bool },
    // Tag 83 (`Unpause`) was retired in Phase D (any seat may resume any pause).
    /// A player sets the AI style (`NPC_AISTYLE_*`) of party member `who`
    /// on the Character Sheet, as `SetNPCAIStyle` sets it
    /// (`script::party::OFFERED_AI_STYLES`). A seat sets it for the
    /// companion it plays, and the first seat for every companion no other
    /// seat plays. It runs while the party is paused too.
    AiStyle {
        who: crate::snapshot::SimId,
        style: u8,
    },
    /// A player's routed target-walk in `GroundNav` mode requests crossing a
    /// validated off-mesh navigation link (`target_view` -> `move_actors`).
    CrossLink { link_index: u32, reverse: bool },
    /// Cell-qualified wrapper routing an object-index or cell-local action to
    /// an explicit active cell in `UniverseMode::MultiCell` (`PR 4.0b` / `H7`).
    InCell {
        cell: crate::CellId,
        action: Box<Action>,
    },
    /// The client of this seat has loaded `cell`, or no longer has it. When
    /// portals wait for clients (`Universe::set_portals_wait`), the character of
    /// the seat can only go into cells that are ready. Only the host orders it,
    /// and it refuses this action from every client.
    CellReady { cell: crate::CellId, ready: bool },
    /// The seat's character sits down in a vehicle (by its number in the
    /// world). `seat` is the place of the vehicle's seat in its record. In a
    /// vehicle already, the character changes to that seat. The use key leaves
    /// the vehicle (`buttons::USE`).
    EnterSeat {
        vehicle: crate::snapshot::SimId,
        seat: u8,
    },
    /// A guest says who its own character is, as its player chose it in
    /// character creation (`world::scripts::own_character`). It counts once.
    MakeCharacter(Box<crate::creation::Creation>),
    /// A guest brings its character from a save of its own (`crate::brought`). It counts once,
    /// and only where the project allows it.
    BringCharacter(Box<crate::brought::Brought>),
    /// What the AI pilots do who fly in the squad of the player's ship.
    OrderWing(WingOrder),
    /// What the player's ship does by itself, without anybody who steers it.
    OrderHelm(HelmOrder),
    /// What the player wants of one ship of the squad, of a companion, of the workshop that
    /// the vehicle is at, or of the missiles of the own seat. The screen for the vehicle and the
    /// keys of a seat send it.
    OrderCraft(CraftOrder),
    /// Where the player's ship travels. Only a universe whose cells of open space live
    /// can carry it out.
    OrderTravel(TravelOrder),
    /// The answer of the project's approver to a trade that waits
    /// (`sim_core::campaign::TradeApprover`). Only the host sends it.
    AnswerTrade {
        /// The number that the trade has while it waits.
        number: u64,
        /// Why the trade does not happen. Without a reason it happens.
        refusal: Option<String>,
    },
    /// The player rests or waits, and the campaign's clock goes forward by this many seconds.
    /// The host has to ask for it, and when players are in several areas, somebody in each of them
    /// too (`ClockRule`).
    SkipTime { seconds: u32 },
    /// What the player does on a screen of a mod.
    UseScreen(Box<ScreenUse>),
    /// The player accepts or refuses a duel or a war that waits for its answer
    /// (`module::Allegiances::asked`).
    AnswerAgreement {
        /// The number of the question. Without one the oldest question for the player counts.
        number: Option<u64>,
        accept: bool,
    },
    /// The player gives up every duel and every war of its character.
    GiveUp,
    /// The program that steps the world changes something in it (`world::host_orders`). It belongs
    /// to no player, whatever its seat is, and the network takes none from a player.
    Host(Box<HostOrder>),
}

/// What the program that steps the world can change in it (`Action::Host`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostOrder {
    /// A craft comes into the cell in the state in which another program had it, with its damage,
    /// its fitted parts and its cargo ([`Self::craft`]). `Action::in_cell` names the cell. It gets
    /// a new number, and the event `vehicle.created` tells the number together with `key`.
    Craft {
        /// The program's own number for it.
        key: u32,
        state: Vec<u8>,
    },
    /// The row that `of` has in a component of a mod. Without bytes the row goes away.
    Component {
        of: crate::snapshot::SimId,
        mod_id: String,
        component: String,
        bytes: Option<Vec<u8>>,
    },
    /// A character sits down in a seat of a craft in the same cell. [`sim_core::InternId::NONE`]
    /// is the first free one.
    Seat {
        who: crate::snapshot::SimId,
        craft: crate::snapshot::SimId,
        seat: sim_core::InternId,
    },
    /// The cell of open space that `craft` is in runs on without players, and a stored one comes
    /// back for it. The order counts until another one with `keeps` off.
    KeepActive {
        craft: crate::snapshot::SimId,
        keeps: bool,
    },
}

impl HostOrder {
    /// A craft with the state `state`, for example out of a snapshot of another world.
    pub fn craft(key: u32, state: &sim_world::craft::CraftState) -> Self {
        let mut out = Writer::default();
        let list = [(crate::snapshot::SimId(0), state.clone())];
        sim_world::craft::CraftState::encode_list(&list, &mut out);
        Self::Craft { key, state: out.0 }
    }

    /// The entity whose cell carries out the order.
    pub fn about(&self) -> Option<crate::snapshot::SimId> {
        match self {
            // The universe does the second one, and not a cell.
            Self::Craft { .. } | Self::KeepActive { .. } => None,
            Self::Component { of, .. } => Some(*of),
            Self::Seat { craft, .. } => Some(*craft),
        }
    }

    fn encode(&self, out: &mut Writer) {
        match self {
            Self::Craft { key, state } => {
                out.u8(0);
                out.u32(*key);
                out.section(state);
            }
            Self::Component {
                of,
                mod_id,
                component,
                bytes,
            } => {
                out.u8(1);
                out.u32(of.0);
                out.string(mod_id);
                out.string(component);
                out.u8(u8::from(bytes.is_some()));
                if let Some(bytes) = bytes {
                    out.section(bytes);
                }
            }
            Self::Seat { who, craft, seat } => {
                out.u8(2);
                out.u32(who.0);
                out.u32(craft.0);
                seat.encode(out);
            }
            Self::KeepActive { craft, keeps } => {
                out.u8(3);
                out.u32(craft.0);
                out.u8(u8::from(*keeps));
            }
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        use crate::snapshot::SimId;
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::Craft {
                key: input.u32()?,
                state: input.section()?.to_vec(),
            },
            1 => Self::Component {
                of: SimId(input.u32()?),
                mod_id: input.string()?,
                component: input.string()?,
                bytes: match input.u8()? {
                    0 => None,
                    _ => Some(input.section()?.to_vec()),
                },
            },
            2 => Self::Seat {
                who: SimId(input.u32()?),
                craft: SimId(input.u32()?),
                seat: sim_core::InternId::decode(input)?,
            },
            3 => Self::KeepActive {
                craft: SimId(input.u32()?),
                keeps: input.u8()? != 0,
            },
            _ => return Err(input.invalid("order of the host", at)),
        })
    }
}

/// What a player does on a screen of a mod (`Action::UseScreen`). The mod hears of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenUse {
    /// A screen opened without the host, such as with a key. The name has the mod in front, such
    /// as `my-mod:market_terminal`.
    Opened { screen: String },
    /// The screen that the player had open is closed.
    Closed,
    /// The screen shows these rows of a table and does not have them yet.
    Ask {
        table: String,
        first: u32,
        rows: u16,
    },
    /// The player used a button or chose a row.
    Press {
        control: String,
        /// The row of the table `table` that the player chose. It has the key that the mod gave
        /// it. A screen without a chosen row has none.
        row: Option<TableRow>,
        /// The number on the screen, such as how many of something to buy.
        number: i32,
    },
}

/// A row of a table on a screen of a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableRow {
    pub table: String,
    pub key: i64,
}

impl ScreenUse {
    fn encode(&self, out: &mut Writer) {
        match self {
            Self::Opened { screen } => {
                out.u8(0);
                out.string(screen);
            }
            Self::Closed => out.u8(1),
            Self::Ask { table, first, rows } => {
                out.u8(2);
                out.string(table);
                out.u32(*first);
                out.u16(*rows);
            }
            Self::Press {
                control,
                row,
                number,
            } => {
                out.u8(3);
                out.string(control);
                out.u8(u8::from(row.is_some()));
                if let Some(TableRow { table, key }) = row {
                    out.string(table);
                    out.u64(*key as u64);
                }
                out.u32(*number as u32);
            }
        }
    }

    fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let name = |input: &mut Reader| {
            let at = input.at();
            let name = input.string()?;
            match name.len() <= MOST_SCREEN_NAME_BYTES {
                true => Ok(name),
                false => Err(input.invalid("name on a screen", at)),
            }
        };
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::Opened {
                screen: name(input)?,
            },
            1 => Self::Closed,
            2 => Self::Ask {
                table: name(input)?,
                first: input.u32()?,
                rows: input.u16()?,
            },
            3 => Self::Press {
                control: name(input)?,
                row: match input.u8()? {
                    0 => None,
                    _ => Some(TableRow {
                        table: name(input)?,
                        key: input.u64()? as i64,
                    }),
                },
                number: input.u32()? as i32,
            },
            _ => return Err(input.invalid("use of a screen", at)),
        })
    }
}

/// Where a ship travels (`Action::OrderTravel`). A player in a seat with the channel `helm`
/// or `flight` can say it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TravelOrder {
    /// The ship stops charging, or it returns from a fast flight to its usual speed. A jump
    /// that has begun goes on.
    Stop,
    /// The ship goes there.
    Go(Goal),
}

impl TravelOrder {
    fn encode(self, out: &mut Writer) {
        out.u8(u8::from(self != Self::Stop));
        if let Self::Go(goal) = self {
            goal.encode(out);
        }
    }

    fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let at = input.at();
        match input.u8()? {
            0 => Ok(Self::Stop),
            1 => Ok(Self::Go(Goal::decode(input)?)),
            _ => Err(input.invalid("order to travel", at)),
        }
    }
}

/// An order for the helm of a ship (`Action::OrderHelm`). A player in a seat with the
/// channel `helm` or `flight` can give it. It ends when somebody steers by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelmOrder {
    /// The order that the ship has now ends.
    End,
    /// The ship turns to where the player looks, and flies on with this share of its
    /// top speed. 255 is all of it.
    Course { speed: u8 },
    /// The ship stays `far_m` metres away from a craft, and `side` points there. With 0
    /// it stays as far away as it is now.
    Keep {
        /// Without a number it is the target of the player's missiles. When they have
        /// none it is the craft that is closest to where the ship points.
        to: Option<crate::snapshot::SimId>,
        side: HelmSide,
        far_m: u16,
        speed: u8,
    },
}

impl HelmOrder {
    fn encode(self, out: &mut Writer) {
        match self {
            Self::End => out.u8(0),
            Self::Course { speed } => {
                out.u8(1);
                out.u8(speed);
            }
            Self::Keep {
                to,
                side,
                far_m,
                speed,
            } => {
                out.u8(2 + u8::from(to.is_some()));
                if let Some(to) = to {
                    out.u32(to.0);
                }
                side.encode(out);
                out.u16(far_m);
                out.u8(speed);
            }
        }
    }

    fn decode(input: &mut Reader) -> Result<Self, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => Self::End,
            1 => Self::Course { speed: input.u8()? },
            code @ (2 | 3) => Self::Keep {
                to: (code == 3)
                    .then(|| input.u32().map(crate::snapshot::SimId))
                    .transpose()?,
                side: HelmSide::decode(input)?,
                far_m: input.u16()?,
                speed: input.u8()?,
            },
            _ => return Err(input.invalid("order for a helm", at)),
        })
    }
}

/// An order that a player gives to the AI pilots in the own squad
/// (`Action::OrderWing`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WingOrder {
    /// They attack the enemies that they find.
    Free = 0,
    /// They stay in the formation and attack nobody.
    Follow = 1,
    /// They attack the target of the player's missiles. Without one they attack the
    /// enemy that is closest to where the player's ship points.
    Attack = 2,
    /// They stay where they are and attack nobody.
    Hold = 3,
}

impl WingOrder {
    pub const ALL: [Self; 4] = [Self::Free, Self::Follow, Self::Attack, Self::Hold];

    fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let at = input.at();
        let code = usize::from(input.u8()?);
        let order = Self::ALL.get(code);
        order
            .copied()
            .ok_or_else(|| input.invalid("order for a squad", at))
    }
}

/// An order from the screen for the vehicle that the player's character sits in
/// (`Action::OrderCraft`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CraftOrder {
    /// One ship of the player's squad gets an order of its own.
    Ship {
        ship: crate::snapshot::SimId,
        order: WingOrder,
    },
    /// A companion takes this seat of the player's vehicle, and walks there first when it is
    /// necessary. Without a seat the companion gets out of the vehicle that it sits in.
    Crew {
        who: crate::snapshot::SimId,
        seat: Option<sim_core::InternId>,
    },
    /// The workshop puts this part into this hardpoint of the player's vehicle. Without a part it
    /// takes out the one that is there.
    Part {
        hardpoint: sim_core::InternId,
        part: Option<sim_core::InternId>,
    },
    /// The player's seat aims at the part in this hardpoint of its target, and its missiles fly
    /// there. Without a hardpoint it aims at the whole craft.
    Aim {
        hardpoint: Option<sim_core::InternId>,
    },
}

impl CraftOrder {
    fn encode(self, out: &mut Writer) {
        let maybe = |out: &mut Writer, id: Option<sim_core::InternId>| {
            id.unwrap_or(sim_core::InternId::NONE).encode(out);
        };
        match self {
            CraftOrder::Ship { ship, order } => {
                out.u8(0);
                out.u32(ship.0);
                out.u8(order as u8);
            }
            CraftOrder::Crew { who, seat } => {
                out.u8(1);
                out.u32(who.0);
                maybe(out, seat);
            }
            CraftOrder::Part { hardpoint, part } => {
                out.u8(2);
                hardpoint.encode(out);
                maybe(out, part);
            }
            CraftOrder::Aim { hardpoint } => {
                out.u8(3);
                maybe(out, hardpoint);
            }
        }
    }

    fn decode(input: &mut Reader<'_>) -> Result<Self, DecodeError> {
        use crate::snapshot::SimId;
        use sim_core::InternId;
        let maybe = |id: InternId| (id != InternId::NONE).then_some(id);
        let at = input.at();
        Ok(match input.u8()? {
            0 => CraftOrder::Ship {
                ship: SimId(input.u32()?),
                order: WingOrder::decode(input)?,
            },
            1 => CraftOrder::Crew {
                who: SimId(input.u32()?),
                seat: maybe(InternId::decode(input)?),
            },
            2 => CraftOrder::Part {
                hardpoint: InternId::decode(input)?,
                part: maybe(InternId::decode(input)?),
            },
            3 => CraftOrder::Aim {
                hardpoint: maybe(InternId::decode(input)?),
            },
            _ => return Err(input.invalid("order for a vehicle", at)),
        })
    }
}

/// A rebuild's second class byte when it has none (`ArenaOrder::Rebuild`).
const NO_CLASS: u8 = u8::MAX;

/// What a player orders in a combat arena (`world::arena`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ArenaOrder {
    /// A creature of this template, hostile, ahead of the seat's body.
    Spawn(String),
    /// Every creature not of the party gone.
    Clear,
    /// The seat's body's god mode (`sheet::flags::IMMORTAL`) on or off.
    God,
    /// The seat's body knocked out in JA's death `n` (1 to 19,
    /// `BOTH_DEATH1`…), revived where it lies `falls::ARENA_REVIVE_MS` later
    /// (a playtester's look at each death's get-up).
    Down(u8),
    /// The Debug Mode character page's orders (`world::arena::edits`). Each sets a
    /// value and never adds to one, so an order sent twice does no harm.
    /// `who` is the party member changed: the seat's own character, or a
    /// companion no other seat plays.
    ///
    /// `who` rebuilt as a character of class `class` (`classes.2da` row)
    /// at total level `level`, every level's picks the game's own. With
    /// `second`, that many of the levels are in a second class taken on
    /// top of the first (`levels::Classes::second_classes`): a K1 Jedi
    /// class on a soldier, scout or scoundrel, or a TSL prestige class on a
    /// Jedi base class.
    Rebuild {
        who: crate::snapshot::SimId,
        class: u8,
        level: u8,
        second: Option<(u8, u8)>,
    },
    /// `who`'s ability `ability` (`Ability` order) at `score`.
    Ability {
        who: crate::snapshot::SimId,
        ability: u8,
        score: u8,
    },
    /// `who`'s ranks in skill `skill` (`skills.2da` row).
    Skill {
        who: crate::snapshot::SimId,
        skill: u8,
        ranks: u8,
    },
    /// `who`'s alignment, 0 (dark) to 100 (light).
    Alignment {
        who: crate::snapshot::SimId,
        good_evil: u8,
    },
    /// `who`, a player's own character, made the Debug Mode map's starting
    /// character again (`sheet`), with full hit points and Force points. A
    /// companion is never restored: the terminal keeps no starting state
    /// of its own.
    Restore {
        who: crate::snapshot::SimId,
        sheet: Box<crate::combat::Sheet>,
    },
}

/// A console order that changes the game (`Action::Cheat`,
/// `world::cheats`). `Credits` and `Xp` add to the party's totals (clamped
/// between 0 and the console limits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheatOrder {
    /// Who may cheat from now on. Only the first seat may send it.
    Policy(crate::world::cheats::Rule),
    /// `count` of the item of this template added to the party's inventory.
    Item { template: String, count: u16 },
    /// This many credits added to the party's credits (taken away when
    /// negative). The total stays between 0 and the console's limit.
    Credits(i32),
    /// This many experience points added to the party's experience. The
    /// total stays between 0 and the console's limit.
    Xp(i32),
    /// `who` given full hit points and Force points. With no one named,
    /// every party member the seat may change.
    Heal { who: Option<crate::snapshot::SimId> },
    /// The creature `who` killed in the normal way, so its death script
    /// runs.
    Kill { who: Mark },
    /// The script global `name` set to `value`. A boolean global is set
    /// true for any value but 0.
    Global { name: String, value: i32 },
    /// The script `resref` run with `who` as its caller, or with no caller
    /// when no one is named. The script reads `params` with KOTOR 2's
    /// `GetScriptParameter` and `GetScriptStringParameter`.
    Script {
        resref: String,
        who: Option<crate::snapshot::SimId>,
        params: ScriptParams,
    },
    /// Vehicles of this record put next to the character that the player plays now
    /// (`Call`).
    Vehicle(Call),
    /// Other parts for the vehicle that the player's character sits in. The record
    /// is that of a set of parts, or that of the vehicle for its usual parts.
    Refit(sim_core::InternId),
    /// Changes nothing but the mark that the game was cheated. The console's
    /// `warp` sends it, because a warp skips parts of the story outside the
    /// simulation.
    Warped,
}

/// Vehicles that a player asks for (`CheatOrder::Vehicle`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Call {
    /// The record of the vehicle. The record of a set of parts (`loadout`) stands for
    /// its vehicle with these parts.
    pub vehicle: sim_core::InternId,
    /// The record of the AI pilot who flies each of them.
    pub pilot: Option<sim_core::InternId>,
    /// How many there are. Several ones with AI pilots are a squad.
    pub count: u8,
    /// The pilots fight for the party, and the ship that the player sits in leads
    /// them. Otherwise they are enemies.
    pub is_ally: bool,
}

/// The parameters a console command gives the script it runs
/// (`CheatOrder::Script`). KOTOR 2's `GetScriptParameter(1)` to
/// `GetScriptParameter(5)` read `numbers`, and `GetScriptStringParameter`
/// reads `text`, as they read a conversation script's parameters. `text` is
/// game text, one character for each byte (`fmt_odyssey::code_page`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScriptParams {
    pub numbers: [i32; 5],
    pub text: String,
}

impl ScriptParams {
    /// Whether every number is 0 and the text is empty, as a script without
    /// parameters reads them.
    pub fn is_empty(&self) -> bool {
        self.numbers == [0; 5] && self.text.is_empty()
    }
}

/// An object a cheat order names: by its id, or by its tag (the nearest
/// object so tagged to the seat's body).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mark {
    Id(crate::snapshot::SimId),
    Tag(String),
}

/// What a seat asks of its body's readied grenade (`Action::Grenade`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrenadeOrder {
    /// Readies a grenade, or puts it away when one is readied. The grenades
    /// slot of the action bar and the power wheel's grenades entry send it.
    Toggle,
    /// Puts a readied grenade away, and does nothing when none is readied.
    PutAway,
}

/// One change to an action bar (`Action::Bar`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarEdit {
    /// Puts `content` in `slot`. If `content` is already on the bar, the two
    /// slots swap their contents (`Bar::put`).
    Put {
        slot: u8,
        content: crate::combat::bar::Content,
    },
    /// Empties `slot`.
    Clear { slot: u8 },
    /// Hides the power of `spells.2da` row `row` from the power wheel, or
    /// shows it again (`Bar::hide`).
    Hide { row: u16, hide: bool },
}

impl BarEdit {
    fn encode(&self, out: &mut Writer) {
        match *self {
            BarEdit::Put { slot, content } => {
                let (tag, value) = content.code();
                out.u8(0);
                out.u8(slot);
                out.u8(tag);
                out.u16(value);
            }
            BarEdit::Clear { slot } => {
                out.u8(1);
                out.u8(slot);
            }
            BarEdit::Hide { row, hide } => {
                out.u8(2);
                out.u16(row);
                out.u8(u8::from(hide));
            }
        }
    }

    fn decode(input: &mut Reader) -> Result<BarEdit, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => {
                let slot = input.u8()?;
                let at = input.at();
                let (tag, value) = (input.u8()?, input.u16()?);
                let content = crate::combat::bar::Content::from_code(tag, value)
                    .ok_or_else(|| input.invalid("action bar content", at))?;
                BarEdit::Put { slot, content }
            }
            1 => BarEdit::Clear { slot: input.u8()? },
            2 => {
                let row = input.u16()?;
                let at = input.at();
                let hide = match input.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(input.invalid("action bar hide flag", at)),
                };
                BarEdit::Hide { row, hide }
            }
            _ => return Err(input.invalid("action bar edit", at)),
        })
    }
}

/// One change an upgrade bench's visit makes to an item: an upgrade the
/// party carries fitted, what `replace` names taken out for it (`Fit`'s), or
/// the upgrade of a row (TSL's: a slot) taken out (`Unfit`'s).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fitting {
    In { upgrade: u32, replace: Option<u8> },
    Out(u8),
}

impl Fitting {
    fn encode(&self, out: &mut Writer) {
        let (taken, upgrade, row) = match *self {
            Fitting::In { upgrade, replace } => (0, upgrade, replace.unwrap_or(u8::MAX)),
            Fitting::Out(row) => (1, 0, row),
        };
        out.u8(taken);
        out.u32(upgrade);
        out.u8(row);
    }

    fn decode(input: &mut Reader) -> Result<Fitting, DecodeError> {
        let at = input.at();
        let (taken, upgrade, row) = (input.u8()?, input.u32()?, input.u8()?);
        Ok(match (taken, upgrade) {
            (0, upgrade) => Fitting::In {
                upgrade,
                replace: Some(row).filter(|row| *row != u8::MAX),
            },
            (1, 0) => Fitting::Out(row),
            _ => return Err(input.invalid("fitting", at)),
        })
    }
}

/// The bench an item creation action is at: its table, the lab station's
/// or the workbench's, and whose skills it uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workbench {
    pub list: String,
    pub lab: bool,
    pub maker: u32,
}

impl Workbench {
    fn encode(&self, out: &mut Writer) {
        out.string(&self.list);
        out.u8(u8::from(self.lab));
        out.u32(self.maker);
    }

    fn decode(input: &mut Reader) -> Result<Workbench, DecodeError> {
        Ok(Workbench {
            list: input.string()?,
            lab: input.u8()? != 0,
            maker: input.u32()?,
        })
    }
}

/// The bench a shown screen (`notice::Bench`) is, as its buttons send it.
impl From<&crate::notice::Bench> for Workbench {
    fn from(shown: &crate::notice::Bench) -> Workbench {
        Workbench {
            list: shown.list.clone(),
            lab: shown.lab,
            maker: shown.maker,
        }
    }
}

/// What a Use does to its object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// A door or a container.
    Open,
    /// A door.
    Close,
    /// A creature or placeable that speaks.
    Talk,
    /// A placeable (`OnUsed`), or what speaks.
    Use,
}

impl Verb {
    pub const ALL: [Verb; 4] = [Verb::Open, Verb::Close, Verb::Talk, Verb::Use];

    fn code(self) -> u8 {
        self as u8
    }

    fn of(code: u8) -> Option<Verb> {
        Verb::ALL.get(usize::from(code)).copied()
    }
}

const OPEN: u8 = 4;
const CLOSE: u8 = 1;
const TAKE: u8 = 2;
const TAKE_ALL: u8 = 3;
const BUY: u8 = 5;
const SELL: u8 = 6;
const LEAVE: u8 = 7;
const EQUIP: u8 = 8;
const UNEQUIP: u8 = 9;
const LEVEL_UP: u8 = 10;
const UNLOCK: u8 = 11;
const CHOOSE_PARTY: u8 = 12;
const SET_LEADER: u8 = 13;
const PUT: u8 = 14;
const TRAVEL: u8 = 15;
const USE: u8 = 16;
const BREAK: u8 = 17;
const EQUIP_ON: u8 = 18;
const UNEQUIP_FROM: u8 = 19;
const RESUME: u8 = 20;
const READY: u8 = 21;
const FORCE: u8 = 22;
const REVIVE: u8 = 23;
const SOLO: u8 = 24;
const USE_ITEM: u8 = 25;
const FIT: u8 = 26;
const UNFIT: u8 = 27;
const PAZAAK: u8 = 30;
const DISARM: u8 = 31;
const RECOVER: u8 = 32;
const LEAD: u8 = 33;
const SHOW_PARTY: u8 = 34;
const HOLSTER: u8 = 35;
const REQUEST: u8 = 36;
const WATCH: u8 = 37;
const MINE: u8 = 38;
const BREAKDOWN: u8 = 39;
const CREATE: u8 = 40;
const ASSEMBLE: u8 = 41;
const SCREEN_OPENED: u8 = 44;
const FORM: u8 = 47;
const SWITCH_WEAPONS: u8 = 51;
const SWITCH_WEAPONS_ON: u8 = 52;
const FORFEIT: u8 = 53;
const ARENA: u8 = 54;
const CAST: u8 = 55;
const LEVEL_UP_ON: u8 = 56;
const NEXT_FEAT: u8 = 57;
const PICK_ITEM: u8 = 58;
const SUB_SCREEN: u8 = 59;
const RETURN_TO_SHIP: u8 = 60;
const TAKE_SOME: u8 = 61;
const PUT_SOME: u8 = 62;
const SCREEN_CLOSED: u8 = 63;
const PICK_STANCE: u8 = 64;
const BAR: u8 = 65;
const FEAT: u8 = 66;
const GRENADE: u8 = 67;
const MINE_KIT: u8 = 68;
const PLAY: u8 = 69;
const JOIN_TALKS: u8 = 72;
const SCREEN: u8 = 73;
const DIALOG_PICK: u8 = 74;
const CHEAT: u8 = 75;
// Tags 76..=80 are reserved for pull request 883 (Multi-PC co-op).
const MOD_ACTION: u8 = 81;
const SET_MOD_MODE: u8 = 82;
// Tag 83 (`Unpause`) is retired and kept reserved; older replays read and drop
// tag 83 and its 1-byte order (`decode_in_replay`).
const RETIRED_UNPAUSE: u8 = 83;
const AI_STYLE: u8 = 84;
const BASH: u8 = 85;
const CROSS_LINK: u8 = 86;
const PICK_MINE: u8 = 87;
const IN_CELL: u8 = 88;
const CELL_READY: u8 = 89;
const ENTER_SEAT: u8 = 90;
const TRAVEL_TO: u8 = 91;
const MAKE_CHARACTER: u8 = 92;
const ORDER_WING: u8 = 93;
const ORDER_HELM: u8 = 94;
const ORDER_TRAVEL: u8 = 95;
const ANSWER_TRADE: u8 = 96;
const SKIP_TIME: u8 = 97;
const USE_SCREEN: u8 = 98;
const ORDER_CRAFT: u8 = 99;
const BRING_CHARACTER: u8 = 100;
/// Only recordings have it, because no player may send it.
const HOST: u8 = 101;
const ANSWER_AGREEMENT: u8 = 120;
const GIVE_UP: u8 = 121;

/// A cheat order's optional object: `u32::MAX` for none.
const NO_ONE: u32 = u32::MAX;

fn encode_someone(out: &mut Writer, who: Option<crate::snapshot::SimId>) {
    out.u32(who.map_or(NO_ONE, |who| who.0));
}

fn decode_someone(input: &mut Reader) -> Result<Option<crate::snapshot::SimId>, DecodeError> {
    let who = input.u32()?;
    Ok((who != NO_ONE).then_some(crate::snapshot::SimId(who)))
}

impl CheatOrder {
    fn encode(&self, out: &mut Writer) {
        match self {
            CheatOrder::Policy(rule) => {
                out.u8(0);
                out.u8(rule.code());
            }
            CheatOrder::Item { template, count } => {
                out.u8(1);
                out.string(template);
                out.u16(*count);
            }
            CheatOrder::Credits(amount) => {
                out.u8(2);
                out.u32(*amount as u32);
            }
            CheatOrder::Xp(total) => {
                out.u8(3);
                out.u32(*total as u32);
            }
            CheatOrder::Heal { who } => {
                out.u8(4);
                encode_someone(out, *who);
            }
            CheatOrder::Kill { who: Mark::Id(id) } => {
                out.u8(5);
                out.u32(id.0);
            }
            CheatOrder::Kill {
                who: Mark::Tag(tag),
            } => {
                out.u8(6);
                out.string(tag);
            }
            CheatOrder::Global { name, value } => {
                out.u8(7);
                out.string(name);
                out.u32(*value as u32);
            }
            CheatOrder::Script {
                resref,
                who,
                params,
            } if params.is_empty() => {
                out.u8(8);
                out.string(resref);
                encode_someone(out, *who);
            }
            CheatOrder::Script {
                resref,
                who,
                params,
            } => {
                out.u8(10);
                out.string(resref);
                encode_someone(out, *who);
                for number in params.numbers {
                    out.u32(number as u32);
                }
                out.string(&params.text);
            }
            CheatOrder::Warped => out.u8(9),
            CheatOrder::Vehicle(call) => {
                out.u8(11);
                call.vehicle.encode(out);
                out.u8(u8::from(call.pilot.is_some()));
                if let Some(pilot) = call.pilot {
                    pilot.encode(out);
                }
                out.u8(call.count);
                out.u8(u8::from(call.is_ally));
            }
            CheatOrder::Refit(parts) => {
                out.u8(12);
                parts.encode(out);
            }
        }
    }

    fn decode(input: &mut Reader) -> Result<CheatOrder, DecodeError> {
        let at = input.at();
        Ok(match input.u8()? {
            0 => {
                let at = input.at();
                let code = input.u8()?;
                let rule = crate::world::cheats::Rule::from_code(code)
                    .ok_or_else(|| input.invalid("cheat rule", at))?;
                CheatOrder::Policy(rule)
            }
            1 => CheatOrder::Item {
                template: input.string()?,
                count: input.u16()?,
            },
            2 => CheatOrder::Credits(input.u32()? as i32),
            3 => CheatOrder::Xp(input.u32()? as i32),
            4 => CheatOrder::Heal {
                who: decode_someone(input)?,
            },
            5 => CheatOrder::Kill {
                who: Mark::Id(crate::snapshot::SimId(input.u32()?)),
            },
            6 => CheatOrder::Kill {
                who: Mark::Tag(input.string()?),
            },
            7 => CheatOrder::Global {
                name: input.string()?,
                value: input.u32()? as i32,
            },
            8 => CheatOrder::Script {
                resref: input.string()?,
                who: decode_someone(input)?,
                params: ScriptParams::default(),
            },
            9 => CheatOrder::Warped,
            10 => {
                let resref = input.string()?;
                let who = decode_someone(input)?;
                let mut numbers = [0; 5];
                for number in &mut numbers {
                    *number = input.u32()? as i32;
                }
                let text = input.string()?;
                CheatOrder::Script {
                    resref,
                    who,
                    params: ScriptParams { numbers, text },
                }
            }
            11 => CheatOrder::Vehicle(Call {
                vehicle: sim_core::InternId::decode(input)?,
                pilot: match flag(input)? {
                    true => Some(sim_core::InternId::decode(input)?),
                    false => None,
                },
                count: input.u8()?,
                is_ally: flag(input)?,
            }),
            12 => CheatOrder::Refit(sim_core::InternId::decode(input)?),
            _ => return Err(input.invalid("cheat order", at)),
        })
    }
}

/// A byte that is 0 (false) or 1 (true), as an action's flag.
fn flag(input: &mut Reader) -> Result<bool, DecodeError> {
    let at = input.at();
    match input.u8()? {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(input.invalid("flag", at)),
    }
}

impl Action {
    pub fn encode(&self, out: &mut Writer) {
        match self {
            Action::Open(container) => {
                out.u8(OPEN);
                out.u32(*container);
            }
            Action::Close(container) => {
                out.u8(CLOSE);
                out.u32(*container);
            }
            Action::Take {
                container,
                item,
                count,
            } => {
                out.u8(if count.is_some() { TAKE_SOME } else { TAKE });
                out.u32(*container);
                out.u32(*item);
                if let Some(count) = count {
                    out.u16(*count);
                }
            }
            Action::TakeAll(container) => {
                out.u8(TAKE_ALL);
                out.u32(*container);
            }
            Action::Put {
                container,
                item,
                count,
            } => {
                out.u8(if count.is_some() { PUT_SOME } else { PUT });
                out.u32(*container);
                out.u32(*item);
                if let Some(count) = count {
                    out.u16(*count);
                }
            }
            Action::LevelUp(choices) => {
                out.u8(LEVEL_UP);
                choices.encode(out);
            }
            Action::LevelUpOn { who, choices } => {
                out.u8(LEVEL_UP_ON);
                out.u32(*who);
                choices.encode(out);
            }
            Action::Buy { store, item } => {
                out.u8(BUY);
                out.u32(*store);
                out.u32(*item);
            }
            Action::Sell { store, item } => {
                out.u8(SELL);
                out.u32(*store);
                out.u32(*item);
            }
            Action::Leave(store) => {
                out.u8(LEAVE);
                out.u32(*store);
            }
            Action::Equip { item, slot } => {
                out.u8(EQUIP);
                out.u32(*item);
                out.u8(*slot);
            }
            Action::Unequip(slot) => {
                out.u8(UNEQUIP);
                out.u8(*slot);
            }
            Action::EquipOn { who, item, slot } => {
                out.u8(EQUIP_ON);
                out.u32(*who);
                out.u32(*item);
                out.u8(*slot);
            }
            Action::UnequipFrom { who, slot } => {
                out.u8(UNEQUIP_FROM);
                out.u32(*who);
                out.u8(*slot);
            }
            Action::Unlock { object, spike } => {
                out.u8(UNLOCK);
                out.u32(*object);
                out.u8(u8::from(spike.is_some()));
                out.u32(spike.unwrap_or(0));
            }
            Action::Use { object, verb } => {
                out.u8(USE);
                out.u32(*object);
                out.u8(verb.code());
            }
            Action::ChooseParty(picks) => {
                out.u8(CHOOSE_PARTY);
                out.u8(u8::from(picks.is_some()));
                let [a, b] = picks.unwrap_or([u8::MAX; 2]);
                out.u8(a);
                out.u8(b);
            }
            Action::ShowParty => out.u8(SHOW_PARTY),
            Action::ScreenOpened => out.u8(SCREEN_OPENED),
            Action::ScreenClosed => out.u8(SCREEN_CLOSED),
            Action::SetLeader(npc) => {
                out.u8(SET_LEADER);
                out.u8(*npc);
            }
            Action::Lead(body) => {
                out.u8(LEAD);
                out.u32(body.0);
            }
            Action::Play(body) => {
                out.u8(PLAY);
                out.u32(body.0);
            }
            Action::Solo(on) => {
                out.u8(SOLO);
                out.u8(u8::from(*on));
            }
            Action::Travel(planet) => {
                out.u8(TRAVEL);
                out.u8(*planet);
            }
            Action::TravelTo(site) => {
                out.u8(TRAVEL_TO);
                site.encode(out);
            }
            Action::Break => out.u8(BREAK),
            Action::Resume => out.u8(RESUME),
            Action::Ready => out.u8(READY),
            Action::Force => out.u8(FORCE),
            Action::Revive(body) => {
                out.u8(REVIVE);
                out.u32(body.0);
            }
            Action::Pazaak(played) => {
                out.u8(PAZAAK);
                played.encode(out);
            }
            Action::UseItem { who, item, target } => {
                out.u8(USE_ITEM);
                out.u32(*who);
                out.u32(*item);
                out.u32(*target);
            }
            Action::Fit {
                item,
                upgrade,
                replace,
            } => {
                out.u8(FIT);
                out.u32(*item);
                out.u32(*upgrade);
                out.u8(replace.unwrap_or(u8::MAX));
            }
            Action::Unfit { item, row } => {
                out.u8(UNFIT);
                out.u32(*item);
                out.u8(*row);
            }
            Action::Disarm(object) => {
                out.u8(DISARM);
                out.u32(*object);
            }
            Action::Recover(object) => {
                out.u8(RECOVER);
                out.u32(*object);
            }
            Action::Bash(object) => {
                out.u8(BASH);
                out.u32(*object);
            }
            Action::Mine { object, kit: None } => {
                out.u8(MINE);
                out.u32(*object);
            }
            Action::Mine {
                object,
                kit: Some(kit),
            } => {
                out.u8(MINE_KIT);
                out.u32(*object);
                out.u32(*kit);
            }
            Action::Holster => out.u8(HOLSTER),
            Action::Request { talk, accept } => {
                out.u8(REQUEST);
                out.u32(*talk);
                out.u8(u8::from(*accept));
            }
            Action::Watch { player } => {
                out.u8(WATCH);
                out.u32(*player);
            }
            Action::Breakdown { bench, item } => {
                out.u8(BREAKDOWN);
                bench.encode(out);
                out.u32(*item);
            }
            Action::Create { bench, row } => {
                out.u8(CREATE);
                bench.encode(out);
                out.u16(*row);
            }
            Action::SwitchWeapons => out.u8(SWITCH_WEAPONS),
            Action::SwitchWeaponsOn { who } => {
                out.u8(SWITCH_WEAPONS_ON);
                out.u32(*who);
            }
            Action::Form(row) => {
                out.u8(FORM);
                out.u16(*row);
            }
            Action::NextFeat { hand } => {
                out.u8(NEXT_FEAT);
                out.u8(*hand);
            }
            Action::PickItem { row } => {
                out.u8(PICK_ITEM);
                out.u16(*row);
            }
            Action::PickMine { row } => {
                out.u8(PICK_MINE);
                out.u8(*row);
            }
            Action::Bar { who, edit } => {
                out.u8(BAR);
                out.u32(*who);
                edit.encode(out);
            }
            Action::Feat { hand, line } => {
                out.u8(FEAT);
                out.u8(*hand);
                out.u8(*line as u8);
            }
            Action::Grenade(order) => {
                out.u8(GRENADE);
                out.u8(match order {
                    GrenadeOrder::Toggle => 0,
                    GrenadeOrder::PutAway => 1,
                });
            }
            Action::Cast { row, target } => {
                out.u8(CAST);
                out.u16(*row);
                out.u32(*target);
            }
            Action::Assemble { item, changes } => {
                out.u8(ASSEMBLE);
                out.u32(*item);
                out.u8(changes.len().min(usize::from(u8::MAX)) as u8);
                for change in changes.iter().take(usize::from(u8::MAX)) {
                    change.encode(out);
                }
            }
            Action::Forfeit => out.u8(FORFEIT),
            Action::SubScreen(page) => {
                out.u8(SUB_SCREEN);
                out.u8(*page);
            }
            Action::ReturnToShip => out.u8(RETURN_TO_SHIP),
            Action::JoinTalks(on) => {
                out.u8(JOIN_TALKS);
                out.u8(u8::from(*on));
            }
            Action::Screen(open) => {
                out.u8(SCREEN);
                out.u8(u8::from(*open));
            }
            Action::DialogPick(pick) => {
                out.u8(DIALOG_PICK);
                let (kind, nth) = match pick {
                    crate::script::dialogue::Pick::Reply(n) => (0u8, *n),
                    crate::script::dialogue::Pick::Skip => (1u8, 0),
                    crate::script::dialogue::Pick::Point(n) => (2u8, *n),
                    crate::script::dialogue::Pick::Leave => (3u8, 0),
                };
                out.u8(kind);
                out.u8(nth);
            }
            Action::PickStance { whom, set } => {
                out.u8(PICK_STANCE);
                out.u32(whom.0);
                out.u8(*set);
            }
            Action::Arena(order) => {
                out.u8(ARENA);
                match order {
                    ArenaOrder::Spawn(template) => {
                        out.u8(0);
                        out.string(template);
                    }
                    ArenaOrder::Clear => out.u8(1),
                    ArenaOrder::God => out.u8(2),
                    ArenaOrder::Down(n) => {
                        out.u8(3);
                        out.u8(*n);
                    }
                    ArenaOrder::Rebuild {
                        who,
                        class,
                        level,
                        second,
                    } => {
                        out.u8(4);
                        out.u32(who.0);
                        out.u8(*class);
                        out.u8(*level);
                        let (second, levels) = second.unwrap_or((NO_CLASS, 0));
                        out.u8(second);
                        out.u8(levels);
                    }
                    ArenaOrder::Ability {
                        who,
                        ability,
                        score,
                    } => {
                        out.u8(5);
                        out.u32(who.0);
                        out.u8(*ability);
                        out.u8(*score);
                    }
                    ArenaOrder::Skill { who, skill, ranks } => {
                        out.u8(6);
                        out.u32(who.0);
                        out.u8(*skill);
                        out.u8(*ranks);
                    }
                    ArenaOrder::Alignment { who, good_evil } => {
                        out.u8(7);
                        out.u32(who.0);
                        out.u8(*good_evil);
                    }
                    ArenaOrder::Restore { who, sheet } => {
                        out.u8(8);
                        out.u32(who.0);
                        sheet.encode(out);
                    }
                }
            }
            Action::Cheat(order) => {
                out.u8(CHEAT);
                order.encode(out);
            }
            Action::Mod {
                mod_index,
                tag,
                payload,
            } => {
                out.u8(MOD_ACTION);
                out.u16(*mod_index);
                out.u16(*tag);
                let len = payload.len().min(sim_core::hooks::MAX_MOD_ACTION_PAYLOAD);
                out.u8(len as u8);
                out.bytes(&payload[..len]);
            }
            Action::SetModMode { mod_index, active } => {
                out.u8(SET_MOD_MODE);
                out.u16(*mod_index);
                out.u8(u8::from(*active));
            }
            Action::AiStyle { who, style } => {
                out.u8(AI_STYLE);
                out.u32(who.0);
                out.u8(*style);
            }
            Action::CrossLink {
                link_index,
                reverse,
            } => {
                out.u8(CROSS_LINK);
                out.u32(*link_index);
                out.u8(u8::from(*reverse));
            }
            Action::InCell { cell, action } => {
                out.u8(IN_CELL);
                out.u32(cell.0);
                action.encode(out);
            }
            Action::CellReady { cell, ready } => {
                out.u8(CELL_READY);
                out.u32(cell.0);
                out.u8(u8::from(*ready));
            }
            Action::EnterSeat { vehicle, seat } => {
                out.u8(ENTER_SEAT);
                out.u32(vehicle.0);
                out.u8(*seat);
            }
            Action::MakeCharacter(creation) => {
                out.u8(MAKE_CHARACTER);
                creation.encode(out);
            }
            Action::BringCharacter(brought) => {
                out.u8(BRING_CHARACTER);
                brought.encode(out);
            }
            Action::OrderWing(order) => {
                out.u8(ORDER_WING);
                out.u8(*order as u8);
            }
            Action::OrderHelm(order) => {
                out.u8(ORDER_HELM);
                order.encode(out);
            }
            Action::OrderCraft(order) => {
                out.u8(ORDER_CRAFT);
                order.encode(out);
            }
            Action::OrderTravel(order) => {
                out.u8(ORDER_TRAVEL);
                order.encode(out);
            }
            Action::AnswerTrade { number, refusal } => {
                out.u8(ANSWER_TRADE);
                out.u64(*number);
                out.u8(u8::from(refusal.is_some()));
                if let Some(why) = refusal {
                    out.string(why);
                }
            }
            Action::SkipTime { seconds } => {
                out.u8(SKIP_TIME);
                out.u32(*seconds);
            }
            Action::UseScreen(used) => {
                out.u8(USE_SCREEN);
                used.encode(out);
            }
            Action::AnswerAgreement { number, accept } => {
                out.u8(ANSWER_AGREEMENT);
                out.u8(u8::from(*accept) | u8::from(number.is_some()) << 1);
                if let Some(number) = number {
                    out.u64(*number);
                }
            }
            Action::GiveUp => out.u8(GIVE_UP),
            Action::Host(order) => {
                out.u8(HOST);
                order.encode(out);
            }
        }
    }

    pub fn decode(input: &mut Reader) -> Result<Action, DecodeError> {
        let at = input.at();
        let tag = input.u8()?;
        Self::decode_tag(input, tag, at)
    }

    /// Decodes one action from a replay tick. When `drop_retired` is true
    /// (older replays written before Phase D), retired tag 83 (`Unpause`) and
    /// its order byte are consumed and dropped (`Ok(None)`).
    pub(crate) fn decode_in_replay(
        input: &mut Reader,
        drop_retired: bool,
    ) -> Result<Option<Action>, DecodeError> {
        let at = input.at();
        let tag = input.u8()?;
        if drop_retired && tag == RETIRED_UNPAUSE {
            let _ = input.u8()?;
            return Ok(None);
        }
        Self::decode_tag(input, tag, at).map(Some)
    }

    fn decode_tag(input: &mut Reader, tag: u8, at: usize) -> Result<Action, DecodeError> {
        Ok(match tag {
            OPEN => Action::Open(input.u32()?),
            CLOSE => Action::Close(input.u32()?),
            TAKE => Action::Take {
                container: input.u32()?,
                item: input.u32()?,
                count: None,
            },
            TAKE_SOME => Action::Take {
                container: input.u32()?,
                item: input.u32()?,
                count: Some(input.u16()?),
            },
            TAKE_ALL => Action::TakeAll(input.u32()?),
            BUY => Action::Buy {
                store: input.u32()?,
                item: input.u32()?,
            },
            SELL => Action::Sell {
                store: input.u32()?,
                item: input.u32()?,
            },
            LEAVE => Action::Leave(input.u32()?),
            EQUIP => Action::Equip {
                item: input.u32()?,
                slot: input.u8()?,
            },
            UNEQUIP => Action::Unequip(input.u8()?),
            EQUIP_ON => Action::EquipOn {
                who: input.u32()?,
                item: input.u32()?,
                slot: input.u8()?,
            },
            UNEQUIP_FROM => Action::UnequipFrom {
                who: input.u32()?,
                slot: input.u8()?,
            },
            LEVEL_UP => Action::LevelUp(crate::levels::Choices::decode(input)?),
            LEVEL_UP_ON => Action::LevelUpOn {
                who: input.u32()?,
                choices: crate::levels::Choices::decode(input)?,
            },
            UNLOCK => {
                let object = input.u32()?;
                let at = input.at();
                let spike = match (input.u8()?, input.u32()?) {
                    (0, 0) => None,
                    (1, item) => Some(item),
                    _ => return Err(input.invalid("spike", at)),
                };
                Action::Unlock { object, spike }
            }
            USE => {
                let object = input.u32()?;
                let at = input.at();
                let verb = Verb::of(input.u8()?).ok_or_else(|| input.invalid("verb", at))?;
                Action::Use { object, verb }
            }
            CHOOSE_PARTY => {
                let at = input.at();
                let picked = input.u8()?;
                let picks = [input.u8()?, input.u8()?];
                Action::ChooseParty(match picked {
                    0 => None,
                    1 => Some(picks),
                    _ => return Err(input.invalid("picks", at)),
                })
            }
            SHOW_PARTY => Action::ShowParty,
            SCREEN_OPENED => Action::ScreenOpened,
            SCREEN_CLOSED => Action::ScreenClosed,
            SET_LEADER => Action::SetLeader(input.u8()?),
            LEAD => Action::Lead(crate::snapshot::SimId(input.u32()?)),
            PLAY => Action::Play(crate::snapshot::SimId(input.u32()?)),
            TRAVEL => Action::Travel(input.u8()?),
            TRAVEL_TO => Action::TravelTo(sim_core::InternId::decode(input)?),
            SOLO => Action::Solo(input.u8()? != 0),
            PUT => Action::Put {
                container: input.u32()?,
                item: input.u32()?,
                count: None,
            },
            PUT_SOME => Action::Put {
                container: input.u32()?,
                item: input.u32()?,
                count: Some(input.u16()?),
            },
            BREAK => Action::Break,
            RESUME => Action::Resume,
            READY => Action::Ready,
            FORCE => Action::Force,
            REVIVE => Action::Revive(crate::snapshot::SimId(input.u32()?)),
            PAZAAK => Action::Pazaak(crate::pazaak::Move::decode(input)?),
            USE_ITEM => Action::UseItem {
                who: input.u32()?,
                item: input.u32()?,
                target: input.u32()?,
            },
            FIT => Action::Fit {
                item: input.u32()?,
                upgrade: input.u32()?,
                replace: Some(input.u8()?).filter(|row| *row != u8::MAX),
            },
            UNFIT => Action::Unfit {
                item: input.u32()?,
                row: input.u8()?,
            },
            DISARM => Action::Disarm(input.u32()?),
            RECOVER => Action::Recover(input.u32()?),
            BASH => Action::Bash(input.u32()?),
            MINE => Action::Mine {
                object: input.u32()?,
                kit: None,
            },
            MINE_KIT => Action::Mine {
                object: input.u32()?,
                kit: Some(input.u32()?),
            },
            HOLSTER => Action::Holster,
            REQUEST => {
                let talk = input.u32()?;
                let at = input.at();
                let accept = match input.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(input.invalid("accept", at)),
                };
                Action::Request { talk, accept }
            }
            WATCH => Action::Watch {
                player: input.u32()?,
            },
            BREAKDOWN => Action::Breakdown {
                bench: Workbench::decode(input)?,
                item: input.u32()?,
            },
            CREATE => Action::Create {
                bench: Workbench::decode(input)?,
                row: input.u16()?,
            },
            FORM => Action::Form(input.u16()?),
            NEXT_FEAT => Action::NextFeat { hand: input.u8()? },
            PICK_ITEM => Action::PickItem { row: input.u16()? },
            PICK_MINE => Action::PickMine { row: input.u8()? },
            BAR => Action::Bar {
                who: input.u32()?,
                edit: BarEdit::decode(input)?,
            },
            FEAT => {
                let hand = input.u8()?;
                let at = input.at();
                let line = crate::combat::bar::FeatLine::ALL
                    .get(usize::from(input.u8()?))
                    .copied()
                    .ok_or_else(|| input.invalid("feat line", at))?;
                Action::Feat { hand, line }
            }
            GRENADE => {
                let at = input.at();
                Action::Grenade(match input.u8()? {
                    0 => GrenadeOrder::Toggle,
                    1 => GrenadeOrder::PutAway,
                    _ => return Err(input.invalid("grenade order", at)),
                })
            }
            CAST => Action::Cast {
                row: input.u16()?,
                target: input.u32()?,
            },
            SWITCH_WEAPONS => Action::SwitchWeapons,
            SWITCH_WEAPONS_ON => Action::SwitchWeaponsOn { who: input.u32()? },
            ASSEMBLE => {
                let item = input.u32()?;
                let changes = (0..input.u8()?)
                    .map(|_| Fitting::decode(input))
                    .collect::<Result<_, _>>()?;
                Action::Assemble { item, changes }
            }
            FORFEIT => Action::Forfeit,
            SUB_SCREEN => Action::SubScreen(input.u8()?),
            RETURN_TO_SHIP => Action::ReturnToShip,
            JOIN_TALKS => Action::JoinTalks(flag(input)?),
            SCREEN => Action::Screen(flag(input)?),
            DIALOG_PICK => {
                let kind = input.u8()?;
                let nth = input.u8()?;
                match kind {
                    0 => Action::DialogPick(crate::script::dialogue::Pick::Reply(nth)),
                    1 => Action::DialogPick(crate::script::dialogue::Pick::Skip),
                    2 => Action::DialogPick(crate::script::dialogue::Pick::Point(nth)),
                    3 => Action::DialogPick(crate::script::dialogue::Pick::Leave),
                    _ => return Err(input.invalid("dialog pick", at)),
                }
            }
            PICK_STANCE => Action::PickStance {
                whom: crate::snapshot::SimId(input.u32()?),
                set: input.u8()?,
            },
            ARENA => {
                let at = input.at();
                Action::Arena(match input.u8()? {
                    0 => ArenaOrder::Spawn(input.string()?),
                    1 => ArenaOrder::Clear,
                    2 => ArenaOrder::God,
                    3 => ArenaOrder::Down(input.u8()?),
                    4 => ArenaOrder::Rebuild {
                        who: crate::snapshot::SimId(input.u32()?),
                        class: input.u8()?,
                        level: input.u8()?,
                        second: match (input.u8()?, input.u8()?) {
                            (NO_CLASS, _) => None,
                            second => Some(second),
                        },
                    },
                    5 => ArenaOrder::Ability {
                        who: crate::snapshot::SimId(input.u32()?),
                        ability: input.u8()?,
                        score: input.u8()?,
                    },
                    6 => ArenaOrder::Skill {
                        who: crate::snapshot::SimId(input.u32()?),
                        skill: input.u8()?,
                        ranks: input.u8()?,
                    },
                    7 => ArenaOrder::Alignment {
                        who: crate::snapshot::SimId(input.u32()?),
                        good_evil: input.u8()?,
                    },
                    8 => ArenaOrder::Restore {
                        who: crate::snapshot::SimId(input.u32()?),
                        sheet: Box::new(crate::combat::Sheet::decode(input)?),
                    },
                    _ => return Err(input.invalid("arena order", at)),
                })
            }
            CHEAT => Action::Cheat(CheatOrder::decode(input)?),
            MOD_ACTION => {
                let mod_index = input.u16()?;
                let tag = input.u16()?;
                let len_at = input.at();
                let len = usize::from(input.u8()?);
                if len > sim_core::hooks::MAX_MOD_ACTION_PAYLOAD {
                    return Err(input.invalid("mod action payload", len_at));
                }
                let payload = input.take(len)?.to_vec();
                Action::Mod {
                    mod_index,
                    tag,
                    payload,
                }
            }
            SET_MOD_MODE => Action::SetModMode {
                mod_index: input.u16()?,
                active: input.u8()? != 0,
            },
            AI_STYLE => Action::AiStyle {
                who: crate::snapshot::SimId(input.u32()?),
                style: input.u8()?,
            },
            CROSS_LINK => {
                let link_index = input.u32()?;
                let rev_at = input.at();
                let reverse = match input.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(input.invalid("cross link reverse", rev_at)),
                };
                Action::CrossLink {
                    link_index,
                    reverse,
                }
            }
            IN_CELL => {
                let cell = crate::CellId(input.u32()?);
                let inner_at = input.at();
                let inner = input.u8()?;
                // The tag is refused before the action behind it is read. A peer
                // could otherwise nest enough of them to overflow the stack.
                if inner == IN_CELL {
                    return Err(input.invalid("nested in-cell action", inner_at));
                }
                Action::InCell {
                    cell,
                    action: Box::new(Action::decode_tag(input, inner, inner_at)?),
                }
            }
            CELL_READY => Action::CellReady {
                cell: crate::CellId(input.u32()?),
                ready: input.u8()? != 0,
            },
            ENTER_SEAT => Action::EnterSeat {
                vehicle: crate::snapshot::SimId(input.u32()?),
                seat: input.u8()?,
            },
            MAKE_CHARACTER => {
                Action::MakeCharacter(Box::new(crate::creation::Creation::decode(input)?))
            }
            BRING_CHARACTER => {
                Action::BringCharacter(Box::new(crate::brought::Brought::decode(input)?))
            }
            ORDER_WING => Action::OrderWing(WingOrder::decode(input)?),
            ORDER_HELM => Action::OrderHelm(HelmOrder::decode(input)?),
            ORDER_CRAFT => Action::OrderCraft(CraftOrder::decode(input)?),
            ORDER_TRAVEL => Action::OrderTravel(TravelOrder::decode(input)?),
            ANSWER_TRADE => Action::AnswerTrade {
                number: input.u64()?,
                refusal: match input.u8()? {
                    0 => None,
                    _ => Some(input.string()?),
                },
            },
            SKIP_TIME => Action::SkipTime {
                seconds: input.u32()?,
            },
            USE_SCREEN => Action::UseScreen(Box::new(ScreenUse::decode(input)?)),
            ANSWER_AGREEMENT => {
                let flags = input.u8()?;
                Action::AnswerAgreement {
                    accept: flags & 1 != 0,
                    number: match flags & 2 {
                        0 => None,
                        _ => Some(input.u64()?),
                    },
                }
            }
            GIVE_UP => Action::GiveUp,
            HOST => Action::Host(Box::new(HostOrder::decode(input)?)),
            _ => return Err(input.invalid("action", at)),
        })
    }

    /// Wraps this action with an explicit target [`crate::CellId`] when targeting
    /// a non-default cell.
    pub fn in_cell(self, cell: crate::CellId) -> Self {
        match self {
            Action::InCell { action, .. } => Action::InCell { cell, action },
            other => Action::InCell {
                cell,
                action: Box::new(other),
            },
        }
    }

    /// The action without the cell that a client named around it.
    pub fn bare(&self) -> &Self {
        match self {
            Action::InCell { action, .. } => action,
            other => other,
        }
    }

    /// Returns the cell-qualified [`TargetRef`] for every object-index and
    /// targeted entity action (`PR 4.0b` / `H7`).
    pub fn target_ref(&self, default_cell: crate::CellId) -> Option<TargetRef> {
        match self {
            Action::InCell { cell, action } => action.target_ref(*cell),
            Action::Open(index)
            | Action::Close(index)
            | Action::Take {
                container: index, ..
            }
            | Action::TakeAll(index)
            | Action::Put {
                container: index, ..
            }
            | Action::Unlock { object: index, .. }
            | Action::Use { object: index, .. }
            | Action::Disarm(index)
            | Action::Recover(index)
            | Action::Mine { object: index, .. }
            | Action::Bash(index) => Some(TargetRef::from_object_index(default_cell, *index)),
            Action::Lead(id)
            | Action::Play(id)
            | Action::Revive(id)
            | Action::PickStance { whom: id, .. }
            | Action::AiStyle { who: id, .. }
            | Action::EnterSeat { vehicle: id, .. } => Some(TargetRef::Entity(*id)),
            _ => None,
        }
    }

    /// Exhaustive routing classification for multi-cell Step 1 dispatch (`PR 4.0b` / `H7`).
    pub fn route(
        &self,
        seat_cell: crate::CellId,
        entity_cell: &dyn Fn(crate::snapshot::SimId) -> Option<crate::CellId>,
    ) -> ActionRoute {
        match self {
            // Whoever sits down in a ship from its inside is in the ship's cell by
            // now, and not in the one that the client named. A guest who says who
            // its character is can also have walked on into another cell.
            Action::InCell { action, .. }
                if matches!(
                    **action,
                    Action::EnterSeat { .. } | Action::MakeCharacter(_) | Action::BringCharacter(_)
                ) =>
            {
                ActionRoute::SeatCell
            }
            // The universe moves ships between star systems, and no cell does. All
            // cells share the campaign's clock and what the mods asked for.
            Action::InCell { action, .. }
                if matches!(
                    **action,
                    Action::OrderTravel(_)
                        | Action::AnswerTrade { .. }
                        | Action::SkipTime { .. }
                        | Action::AnswerAgreement { .. }
                        | Action::GiveUp
                ) =>
            {
                ActionRoute::Universe
            }
            Action::InCell { cell, .. } => ActionRoute::TargetCell(*cell),
            // Universe-global campaign / party / pause / mode controls:
            Action::Break
            | Action::Resume
            | Action::Ready
            | Action::Force
            | Action::ChooseParty(_)
            | Action::ShowParty
            | Action::SetLeader(_)
            | Action::Solo(_)
            | Action::Travel(_)
            | Action::TravelTo(_)
            | Action::ReturnToShip
            | Action::Forfeit
            | Action::SetModMode { .. }
            | Action::JoinTalks(_)
            | Action::Screen(_)
            | Action::ScreenOpened
            | Action::ScreenClosed
            | Action::SubScreen(_)
            | Action::CellReady { .. }
            | Action::OrderTravel(_)
            | Action::AnswerTrade { .. }
            | Action::SkipTime { .. }
            | Action::AnswerAgreement { .. }
            | Action::GiveUp
            | Action::Cheat(_) => ActionRoute::Universe,
            // Cross-cell entity-targeted actions:
            Action::Lead(id)
            | Action::Play(id)
            | Action::Revive(id)
            | Action::PickStance { whom: id, .. }
            | Action::AiStyle { who: id, .. } => match entity_cell(*id) {
                Some(cell) if cell != seat_cell => ActionRoute::TargetCell(cell),
                _ => ActionRoute::SeatCell,
            },
            Action::Host(order) => match order.about().and_then(entity_cell) {
                Some(cell) => ActionRoute::TargetCell(cell),
                None => ActionRoute::SeatCell,
            },
            // Cell-local / seat-cell actions (all 11 object-index actions route
            // via `Action::InCell` when targeting an adjacent cell):
            Action::Open(_)
            | Action::Close(_)
            | Action::Take { .. }
            | Action::TakeAll(_)
            | Action::Put { .. }
            | Action::Buy { .. }
            | Action::Sell { .. }
            | Action::Leave(_)
            | Action::Equip { .. }
            | Action::Unequip(_)
            | Action::EquipOn { .. }
            | Action::UnequipFrom { .. }
            | Action::LevelUp(_)
            | Action::LevelUpOn { .. }
            | Action::Unlock { .. }
            | Action::Use { .. }
            | Action::Pazaak(_)
            | Action::UseItem { .. }
            | Action::Fit { .. }
            | Action::Unfit { .. }
            | Action::Disarm(_)
            | Action::Recover(_)
            | Action::Mine { .. }
            | Action::Bash(_)
            | Action::Holster
            | Action::Request { .. }
            | Action::Watch { .. }
            | Action::Breakdown { .. }
            | Action::Create { .. }
            | Action::SwitchWeapons
            | Action::SwitchWeaponsOn { .. }
            | Action::Form(_)
            | Action::NextFeat { .. }
            | Action::PickItem { .. }
            | Action::PickMine { .. }
            | Action::Bar { .. }
            | Action::Feat { .. }
            | Action::Grenade(_)
            | Action::Cast { .. }
            | Action::Assemble { .. }
            | Action::Arena(_)
            | Action::DialogPick(_)
            | Action::Mod { .. }
            | Action::CrossLink { .. }
            | Action::EnterSeat { .. }
            | Action::MakeCharacter(_)
            | Action::BringCharacter(_)
            | Action::OrderWing(_)
            | Action::OrderHelm(_)
            | Action::OrderCraft(_)
            | Action::UseScreen(_) => ActionRoute::SeatCell,
        }
    }

    /// The container it is about, if it is about one.
    pub fn container(&self) -> Option<ObjectIndex> {
        match self {
            Action::InCell { action, .. } => action.container(),
            Action::Open(container)
            | Action::Close(container)
            | Action::Take { container, .. }
            | Action::TakeAll(container)
            | Action::Put { container, .. } => Some(*container),
            Action::Buy { .. }
            | Action::Sell { .. }
            | Action::Leave(_)
            | Action::Equip { .. }
            | Action::Unequip(_)
            | Action::EquipOn { .. }
            | Action::UnequipFrom { .. }
            | Action::LevelUp(_)
            | Action::LevelUpOn { .. }
            | Action::Unlock { .. }
            | Action::ChooseParty(_)
            | Action::ShowParty
            | Action::SetLeader(_)
            | Action::Lead(_)
            | Action::Play(_)
            | Action::Solo(_)
            | Action::Travel(_)
            | Action::TravelTo(_)
            | Action::Use { .. }
            | Action::Break
            | Action::Resume
            | Action::Ready
            | Action::Force
            | Action::Revive(_)
            | Action::Pazaak(_)
            | Action::UseItem { .. }
            | Action::Fit { .. }
            | Action::Unfit { .. }
            | Action::Disarm(_)
            | Action::Recover(_)
            | Action::Mine { .. }
            | Action::Bash(_)
            | Action::Holster
            | Action::Request { .. }
            | Action::Watch { .. }
            | Action::Breakdown { .. }
            | Action::Create { .. }
            | Action::SwitchWeapons
            | Action::SwitchWeaponsOn { .. }
            | Action::Assemble { .. }
            | Action::Form(_)
            | Action::NextFeat { .. }
            | Action::PickItem { .. }
            | Action::PickMine { .. }
            | Action::Bar { .. }
            | Action::Feat { .. }
            | Action::Grenade(_)
            | Action::Cast { .. }
            | Action::ScreenOpened
            | Action::ScreenClosed
            | Action::SubScreen(_)
            | Action::ReturnToShip
            | Action::Forfeit
            | Action::Arena(_)
            | Action::Cheat(_)
            | Action::PickStance { .. }
            | Action::JoinTalks(_)
            | Action::Screen(_)
            | Action::DialogPick(_)
            | Action::Mod { .. }
            | Action::SetModMode { .. }
            | Action::AiStyle { .. }
            | Action::CrossLink { .. }
            | Action::CellReady { .. }
            | Action::EnterSeat { .. }
            | Action::MakeCharacter(_)
            | Action::BringCharacter(_)
            | Action::OrderWing(_)
            | Action::OrderHelm(_)
            | Action::OrderCraft(_)
            | Action::OrderTravel(_)
            | Action::AnswerTrade { .. }
            | Action::SkipTime { .. }
            | Action::AnswerAgreement { .. }
            | Action::GiveUp
            | Action::Host(_)
            | Action::UseScreen(_) => None,
        }
    }

    /// The action as bytes of its own (the network's message).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Writer::default();
        self.encode(&mut out);
        out.0
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Action, DecodeError> {
        let mut input = Reader::new("action", bytes);
        let action = Action::decode(&mut input)?;
        input.finish()?;
        Ok(action)
    }
}
