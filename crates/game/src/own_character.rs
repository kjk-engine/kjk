//! The character that a joining player brings along (`kjk join --made`, `kjk join --bring`).
//!
//! The host makes the character (`Action::MakeCharacter`), by the rules of a
//! new game, or takes it from a save of the guest (`Action::BringCharacter`). It does not
//! answer. The guest sees in the host's snapshots whether its seat has become that character,
//! and asks again until then.
//!
//! In a project whose guests play characters of their own (`guests = "character"`) a guest who
//! has none yet chooses it in the running game ([`choose`]). Until then the guest flies a remote
//! droid.

use std::time::{Duration, Instant};

use bevy::prelude::{DetectChanges, Local, Res, ResMut, warn};
use sim::action::Action;
use sim::brought;
use sim::creation::Creation;
use sim::persona::Persona;
use sim::{Seat, Snapshot, persona};
use sim_core::campaign::GuestPlays;
use ui::intent::{GuestCharacter, Intent};

use crate::net_join::Joined;
use crate::ui_view::{Ui, UiIntents};

/// How long the guest waits before it asks again. The host makes no character
/// during a fight, so the first request can come to nothing.
const AGAIN: Duration = Duration::from_secs(3);
/// How often the guest asks at most: for one minute.
const TRIES: u8 = 20;

/// A guest without a character is asked for one after so long. The host's snapshots show by then
/// whether the guest has one from before.
const ASKED_AFTER: Duration = Duration::from_secs(2);
/// A guest who closed the screen without a choice is asked again after so long.
const ASKED_AGAIN: Duration = Duration::from_secs(20);
/// What such a guest reads.
const NOBODY_YET: &str = "You fly a remote droid until you have a character. The choice of a character opens again soon.";
/// What the player reads when the character does not come into the world for a while.
const WAITS: &str = "Your character comes into the world when the first player stands in an area and nobody fights.";
/// What the player reads who chose a character that cannot come along.
const FITS_NOT: &str = "This character cannot play here. It is from the other game, or it has a class or a level that this game does not have.";
const OF_ANOTHER: &str =
    "This is a copy of another player's save. Its main character belongs to that player.";

/// What the player reads when the host does not make the character.
pub const REFUSED: &str = "The host's game did not take your character. You keep the character that the host gave you. This happens when guests play companions in the host's game, or when you already made a character there.";

/// Who the character is.
enum Character {
    New(Box<Creation>),
    Old(Box<brought::Brought>),
}

/// A character that the host has not made yet.
pub struct Brought {
    character: Character,
    asked: Option<Instant>,
    tries: u8,
    /// The guest asks as long as it takes, because it plays nobody else.
    is_only: bool,
}

/// What the guest does about its character now.
#[derive(Debug, PartialEq, Eq)]
pub enum Turn {
    Ask(Action),
    Wait,
    /// The guest's seat has become the character.
    Made,
    Refused,
}

/// The main character of the save `id` of this computer, for a guest of the game whose level is
/// `level`. `source` has the files of the game.
pub fn of_save(
    id: &str,
    level: &sim::Level,
    source: &vfs::resolver::Resolver,
) -> Result<brought::Brought, String> {
    let (save, _) = crate::save_view::read(id)?;
    let source = crate::modules::ResolverSource(source);
    let facts = |template: &str| session::item_facts(&source, template);
    let own = brought::Brought::of(&save, Seat(0), facts);
    let own = own.ok_or("The save has no main character that can come along.")?;
    let library = level.scripts();
    let library = library.ok_or("The host's area has no classes for a character.")?;
    let is_tsl = level.game() == sim::combat::passive::Game::Tsl;
    match own.fits(library, is_tsl) {
        true => Ok(own),
        false => Err(FITS_NOT.to_string()),
    }
}

impl Brought {
    /// A new character. With `is_only` the guest has no other one, and asks as long as it takes.
    pub fn new(creation: Creation, is_only: bool) -> Brought {
        Self::of(Character::New(Box::new(creation)), is_only)
    }

    /// A character from a save. `is_only` is as for [`Self::new`].
    pub fn old(character: brought::Brought, is_only: bool) -> Brought {
        Self::of(Character::Old(Box::new(character)), is_only)
    }

    fn of(character: Character, is_only: bool) -> Brought {
        Brought {
            character,
            asked: None,
            tries: 0,
            is_only,
        }
    }

    /// Who the character is in `seat`.
    fn persona(&self, seat: Seat) -> Persona {
        match &self.character {
            Character::New(creation) => creation.guest(seat),
            Character::Old(own) => own.persona.guest(seat),
        }
    }

    fn action(&self) -> Action {
        match &self.character {
            Character::New(creation) => Action::MakeCharacter(creation.clone()),
            Character::Old(own) => Action::BringCharacter(own.clone()),
        }
    }

    /// Whether the player has to hear now that the character waits.
    pub fn is_late(&self) -> bool {
        self.is_only && self.tries == 2
    }

    /// The next step, by the newest snapshot of the host's world.
    pub fn turn(&mut self, world: &Snapshot, seat: Seat, now: Instant) -> Turn {
        let is_made = persona::of(&world.personas, seat) == Some(&self.persona(seat));
        match self.asked {
            Some(_) if is_made => Turn::Made,
            Some(at) if now.duration_since(at) < AGAIN => Turn::Wait,
            _ if self.tries == TRIES && !self.is_only => Turn::Refused,
            _ => {
                self.asked = Some(now);
                self.tries = self.tries.saturating_add(1);
                Turn::Ask(self.action())
            }
        }
    }
}

/// Where a guest is with the choice of a character.
#[derive(Default)]
pub(crate) struct Choosing {
    /// Since when the guest has had no character, or since when the screen has been closed
    /// without a choice.
    since: Option<Instant>,
    is_open: bool,
    /// The guest closed the screen before.
    is_again: bool,
}

/// Whether the guest in `seat` has a character in `world`, also one that waits there for its
/// player.
fn has_character(world: &Snapshot, seat: Seat) -> bool {
    world.own(seat).is_some() || world.absence(seat).is_some()
}

/// Asks a guest who has no character yet for one, in a game whose guests play characters of
/// their own. Where the project lets characters come from another world, the guest can choose one
/// of its saves.
pub(crate) fn choose(
    mut joined: ResMut<Joined>,
    world: Res<crate::sim_host::AuthoritySnapshot>,
    (ui, mut intents): (Option<ResMut<Ui>>, Option<ResMut<UiIntents>>),
    told: Option<ResMut<crate::loot::Told>>,
    mut choosing: Local<Choosing>,
) {
    if joined.is_added() {
        *choosing = Choosing::default();
    }
    let rules = joined.level.session_rules();
    let seat = joined.joining.seat;
    let is_guest = seat != Seat(0) && joined.joining.own_host.is_none();
    if rules.guests != GuestPlays::Character || !is_guest || !joined.has_player() {
        return;
    }
    let (Some(mut ui), Some(mut told)) = (ui, told) else {
        return;
    };
    let ui = &mut *ui;
    let mut chosen = None;
    if let Some(intents) = &mut intents
        && (intents.0.iter()).any(|intent| matches!(intent, Intent::Character(_)))
    {
        for intent in std::mem::take(&mut intents.0) {
            match intent {
                Intent::Character(character) => chosen = Some(character),
                other => intents.0.push(other),
            }
        }
    }
    if let Some(chosen) = chosen {
        *choosing = Choosing::default();
        match brings(&joined, chosen, ui) {
            Ok(own) => joined.joining.brought = Some(own),
            Err(why) => {
                warn!(target: "net", "the character does not come along: {why}");
                told.0.push(why);
            }
        }
        return;
    }
    if let Some(own) = &joined.joining.brought {
        if own.is_late() && !std::mem::replace(&mut choosing.is_again, true) {
            told.0.push(WAITS.into());
        }
        return;
    }
    if !joined.is_playing() || has_character(&world.0, seat) {
        *choosing = Choosing::default();
        return;
    }
    let is_open = ui.stack.has("bring") || ui.stack.has("chargen");
    if is_open {
        return;
    }
    if std::mem::take(&mut choosing.is_open) {
        choosing.since = Some(Instant::now());
        choosing.is_again = true;
        told.0.push(NOBODY_YET.into());
    }
    let since = *choosing.since.get_or_insert_with(Instant::now);
    let wait = if choosing.is_again {
        ASKED_AGAIN
    } else {
        ASKED_AFTER
    };
    // Another screen is not covered by this one.
    if since.elapsed() < wait || ui.stack.is_open() {
        return;
    }
    let screen = match rules.newcomers {
        Some(_) => "bring",
        None => "chargen:guest",
    };
    ui.stack.open(screen, &ui.vm);
    choosing.is_open = true;
}

/// The character that the guest chose, as its game asks the host for it.
fn brings(joined: &Joined, chosen: GuestCharacter, ui: &Ui) -> Result<Brought, String> {
    let lifecycle = joined.lifecycle.as_ref();
    let lifecycle = lifecycle.ok_or("This run has no files of the game.")?;
    let resolver = lifecycle.installer.base_resolver()?;
    match chosen {
        GuestCharacter::Made(made) => {
            let seat = joined.joining.seat;
            let creation = crate::persona::guest_made(&joined.level, resolver, seat, &made)?;
            Ok(Brought::new(creation, true))
        }
        GuestCharacter::Saved(id) => {
            let is_copy = |save: &ui::vm::SaveView| save.id == id && save.from.is_some();
            if ui.vm.saves.iter().any(is_copy) {
                return Err(OF_ANOTHER.into());
            }
            Ok(Brought::old(of_save(&id, &joined.level, resolver)?, true))
        }
    }
}

/// The checks of the character that a guest brings along (`kjk sim probes`, group "own
/// character").
#[cfg(feature = "probes")]
pub fn probes() -> sim::probe::Checks {
    use sim::levels::Choices;
    use sim::probe::check;
    let creation = |name: &str| Creation {
        persona: Persona {
            name: name.to_string(),
            ..sim::fixtures::kitchen_sink().1.snapshot.personas[0].clone()
        },
        abilities: [14; 6],
        choices: Choices {
            class: 0,
            ability: None,
            skills: [0; 8],
            feats: Vec::new(),
            powers: Vec::new(),
        },
    };
    let (_, save) = sim::fixtures::kitchen_sink();
    let world = save.snapshot;
    let seat = Seat(1);
    let began = Instant::now();
    // How often a guest asks a host that never answers, in ten minutes.
    let asks = |is_only: bool| {
        let mut own = Brought::new(creation("Nobody"), is_only);
        let turns = (0..600).map(|second| {
            let now = began + Duration::from_secs(second);
            own.turn(&world, seat, now)
        });
        let turns: Vec<Turn> = turns.collect();
        let asked = turns.iter().filter(|turn| matches!(turn, Turn::Ask(_)));
        (asked.count(), turns.contains(&Turn::Refused))
    };
    let (usual, only) = (asks(false), asks(true));
    let mut there = world.clone();
    let mut own = Brought::new(creation("Mira"), true);
    let first = own.turn(&there, seat, began);
    let of_seat = own.persona(seat);
    let personas = std::sync::Arc::make_mut(&mut there.personas);
    personas.retain(|held| held.seat != seat);
    personas.push(of_seat);
    personas.sort_by_key(|held| held.seat);
    let made = own.turn(&there, seat, began + Duration::from_secs(1));
    vec![
        (
            "a guest who plays nobody else asks as long as it takes",
            check(
                usual == (usize::from(TRIES), true) && only == (200, false),
                format!(
                    "asked and given up: with another character {usual:?}, without one {only:?}"
                ),
            ),
        ),
        (
            "a guest sees that the host made the character",
            check(
                matches!(first, Turn::Ask(_)) && made == Turn::Made,
                format!("after the first request {made:?}"),
            ),
        ),
    ]
}
