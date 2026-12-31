//! Checks that what a server tells a player about their actions arrives as it was sent.

use sim::notice::{CheatOutcome, LevelRefusal, Notice, Screen, Unpickable};
use sim::{InternId, Seat};

use super::msg::Message;
use crate::probes::Probes;

/// A notice of each kind that a server without the game sends, with numbers below zero too.
pub(super) fn every_notice() -> Vec<Notice> {
    let refusals = [
        LevelRefusal::Experience,
        LevelRefusal::Class(3),
        LevelRefusal::Ability,
        LevelRefusal::Feats(2),
        LevelRefusal::Powers(1),
        LevelRefusal::Ranks { skill: 4, most: 7 },
        LevelRefusal::SkillPoints { spent: 300, had: 9 },
        LevelRefusal::Feat(412, Unpickable::NotTheClass),
        LevelRefusal::Feat(1, Unpickable::Needs(511)),
        LevelRefusal::Power(6, Unpickable::Known),
        LevelRefusal::Power(6, Unpickable::Level(12)),
        LevelRefusal::Feat(8, Unpickable::Bab(4)),
        LevelRefusal::Feat(8, Unpickable::Ability(5, 13)),
    ];
    let planet = InternId::of("a planet");
    let journeys = [
        sim::travel::Refusal::NoSuchPlace,
        sim::travel::Refusal::TooClose(planet),
        sim::travel::Refusal::TooFar(planet),
        sim::travel::Refusal::NoWay,
        sim::travel::Refusal::NoDrive,
        sim::travel::Refusal::NotNow,
        sim::travel::Refusal::NoRoom,
        sim::travel::Refusal::NoArea,
    ];
    let cheats = [
        CheatOutcome::Done,
        CheatOutcome::Off,
        CheatOutcome::HostOnly,
        CheatOutcome::NotYours,
        CheatOutcome::Unknown,
        CheatOutcome::Protected,
        CheatOutcome::ArenaOnly,
        CheatOutcome::NoRoom,
        CheatOutcome::WrongPlace,
        CheatOutcome::WrongVehicle,
    ];
    let mut all = vec![
        Notice::Gone {
            item: "g_i_medeqpmnt01".into(),
            by: Some(Seat(2)),
        },
        Notice::Gone {
            item: String::new(),
            by: None,
        },
        Notice::NotOpen,
        Notice::OutOfReach,
        Notice::Empty,
        Notice::NoTrade,
        Notice::NotForSale,
        Notice::CannotAfford,
        Notice::CannotEquip,
        Notice::NotYours { by: Some(Seat(1)) },
        Notice::NotYours { by: None },
        Notice::Said("The gate is open.".into()),
        Notice::Experience(-250),
        Notice::Line(1_406),
        Notice::Count {
            line: 128_535,
            count: -5,
        },
        Notice::Check {
            skill: 211,
            roll: None,
            total: -3,
            dc: 25,
            success: false,
        },
        Notice::Check {
            skill: 211,
            roll: Some(20),
            total: 14,
            dc: 25,
            success: true,
        },
        Notice::Save {
            save: 1_408,
            roll: 1,
            total: -2,
            dc: -1,
            success: false,
        },
        Notice::TrapSeen { name: 77 },
        Notice::Blast {
            sum: 31,
            demolitions: -1,
            strength: 9,
            dc: 40,
            success: true,
        },
        Notice::InCombat,
        Notice::CannotForce,
        Notice::CannotRevive,
        Notice::CannotUse,
        Notice::NotAMember,
        Notice::PortShut,
        Notice::PortLocked,
        Notice::StaysAboard,
        Notice::NoWorkshop,
        Notice::CannotWait,
        Notice::WantsToWait {
            by: Seat(63),
            seconds: 28_800,
        },
        Notice::CannotUpgrade,
    ];
    all.extend(refusals.map(Notice::LevelRefused));
    all.extend(journeys.map(Notice::CannotTravel));
    all.extend(cheats.map(Notice::Cheat));
    all
}

/// The group `notices` of `kjk net probes`.
pub fn run() -> Probes {
    let mut probes = Probes::default();
    let all = every_notice();
    let lost: Vec<&Notice> = all
        .iter()
        .filter(|notice| {
            let bytes = Message::Told((*notice).clone()).to_bytes();
            !matches!(Message::decode(&bytes), Ok(Message::Told(read)) if read == **notice)
        })
        .collect();
    probes.check(
        "every notice arrives as it was sent",
        "a notice of each kind is the same after its bytes were read",
        lost.is_empty(),
        format!("{} notices, not the same: {lost:?}", all.len()),
    );
    let of_the_host = [
        Notice::AutoSave,
        Notice::music_volume(0.5),
        Notice::Show(Screen::LevelUp),
    ];
    let sent = of_the_host.iter().filter(|one| one.to_bytes().is_some());
    let sent: Vec<&Notice> = sent.collect();
    probes.check(
        "no player is told what is only for the host",
        "an autosave, the volume of the music and a screen have no bytes of a notice",
        sent.is_empty(),
        format!("{sent:?}"),
    );
    probes
}
