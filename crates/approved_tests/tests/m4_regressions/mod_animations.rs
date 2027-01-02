//! The animations that mods add to characters (`kjk_anim`): their records, and the numbers that
//! characters play. `kjk_game::mod_anim_probes` checks the movement of a body, and
//! `kjk sim probes --only "animations of mods"` runs it.

use std::sync::Arc;

use kjk_anim::AnimCatalog;
use record::{ContentRecords, parse_record_toml};
use sim::probe::mod_game::Game;
use sim::{SimId, WorldConfig};
use sim_core::campaign::{Request, SessionRules};
use sim_core::interact::{InteractRequest, PairFacing, PairedMove};

/// The animations in a record file of the mod `my-mod`, or everything that is wrong with them.
fn read(records: &str) -> Result<AnimCatalog, String> {
    let records = parse_record_toml(records, "anims.rec.toml")?;
    let own = ContentRecords::default().with(&[("my-mod".to_string(), records)])?;
    record::animations(&own).map_err(|problems| record::list_problems(&problems))
}

/// A record of one animation with these fields.
fn animation(name: &str, fields: &str) -> String {
    format!("[[records]]\nrecord = \"my-mod:anim/{name}\"\n[records.fields]\n{fields}\n")
}

#[test]
fn wrong_animations_say_what_is_wrong() {
    let cases = [
        ("loops = true", "needs `bones`, or `model` and `clip`"),
        ("model = \"n_dancer\"", "clip"),
        ("clip = \"bow\"", "model"),
        (
            "model = \"n_dancer\"\nclip = \"bow\"\nlength_s = 2.0",
            "length_s",
        ),
        (
            "model = \"n_dancer\"\nclip = \"bow\"\nbones.head_g = [{ at_s = 0, turn_deg = [0, 0, 0] }]",
            "either `bones`, or `model` and `clip`",
        ),
        (
            "bones.head_g = [{ at_s = 0, turn_deg = [0, 0, 0] }]",
            "length_s",
        ),
        ("length_s = 1.0\nbones.head_g = []", "bones.head_g"),
        (
            "length_s = 1.0\nbones.head_g = [{ at_s = 0.5 }]",
            "bones.head_g[0]",
        ),
        (
            "length_s = 1.0\nbones.head_g = [{ at_s = 1.5, turn_deg = [0, 0, 0] }]",
            "bones.head_g[0].at_s",
        ),
        (
            "length_s = 1.0\nbones.head_g = [{ at_s = 0.5, turn_deg = [0, 0, 0] }, { at_s = 0.5, turn_deg = [9, 0, 0] }]",
            "bones.head_g[1].at_s",
        ),
        (
            "length_s = 1.0\nbones.head_g = [{ at_s = 0.5, turn_deg = [0, 400, 0] }]",
            "bones.head_g[0].turn_deg",
        ),
        (
            "length_s = 1.0\nbones.rhand_g = [{ at_s = 0.5, points = [0, 0, 0] }]",
            "bones.rhand_g[0].points",
        ),
        (
            "length_s = 1.0\nbones.rhand_g = [{ at_s = 0.0, points = [0, 0, 1] }, { at_s = 0.5, turn_deg = [0, 0, 1] }]",
            "either `turn_deg` or `points`",
        ),
        (
            "length_s = 1.0\nbones.rootdummy = [{ at_s = 0.0, move_m = [0, 0, 11] }]",
            "bones.rootdummy[0].move_m",
        ),
        (
            "length_s = 1.0\nfade_s = 9.0\nbones.head_g = [{ at_s = 0.0, turn_deg = [0, 0, 1] }]",
            "fade_s",
        ),
    ];
    for (fields, says) in cases {
        let text = format!("schema = 1\n{}", animation("wrong", fields));
        let why = read(&text).expect_err(fields);
        assert!(
            why.contains(says) && why.contains("my-mod:anim/wrong"),
            "{fields}: {why}"
        );
    }
    // The reader of the file finds this one, before the record has its name.
    let twice = "length_s = 1.0\nbones.head_g = [{ at_s = 0.0, turn_deg = [0, 0, 1] }]\nbones.HEAD_G = [{ at_s = 0.0, turn_deg = [0, 0, 1] }]";
    let text = format!("schema = 1\n{}", animation("wrong", twice));
    let why = read(&text).expect_err(twice);
    assert!(
        why.contains("[[records]][0].fields.bones.head_g") && why.contains("there twice"),
        "{why}"
    );
}

/// The players of a move name the animations of mods. The numbers follow the order of the names,
/// and they stand far away from those of the games. A save in the middle keeps them.
#[test]
fn characters_play_the_animations_of_mods() {
    const HEAD: &str = "length_s = 1.0\nbones.head_g = [{ at_s = 0.5, turn_deg = [-30, 0, 0] }]";
    let text = format!(
        "schema = 1\n{}{}",
        animation("wave", &format!("loops = true\n{HEAD}")),
        animation("bow", HEAD)
    );
    let all = read(&text).expect("right records");
    let names: Vec<&str> = all.iter().map(|def| def.name.as_str()).collect();
    assert_eq!(names, ["my-mod:anim/bow", "my-mod:anim/wave"]);
    let number = |name: &str| all.get(name).expect("the animation is there").number;
    let numbers = [number("my-mod:anim/bow"), number("my-mod:anim/wave")];
    assert_ne!(numbers[0], numbers[1]);
    assert!(kjk_anim::plays_once(numbers[0]) && !kjk_anim::plays_once(numbers[1]));

    let config = WorldConfig {
        seats: 2,
        ..WorldConfig::one_seat()
    };
    let animations = Arc::new(all.clone());
    let mut game = Game::asking(config, SessionRules::default(), |level| {
        level.with_animations(animations)
    })
    .expect("a game");
    let actors = [game.players[0], game.players[1]];
    let begin = |second: &str| {
        Request::Interact(InteractRequest::Begin(PairedMove {
            actors,
            offset_mm: [0; 3],
            facing: PairFacing::EachOther,
            duration_ms: 2_000,
            animations: ["my-mod:anim/bow".to_string(), second.to_string()],
            flags: 0,
        }))
    };
    let playing = |game: &Game, who: SimId| {
        let fighter = game
            .last
            .get(who)
            .and_then(|entity| entity.fighter.as_ref());
        fighter.and_then(|fighter| Some(fighter.acting?.animation))
    };

    game.ask(begin("my-mod:anim/sing"));
    game.steps(3);
    let refused = game.heard();
    assert!(
        refused
            .iter()
            .any(|(topic, facts)| topic == "change.refused" && facts.contains("animation")),
        "{refused:?}"
    );
    assert_eq!(actors.map(|who| playing(&game, who)), [None, None]);

    game.ask(begin("my-mod:anim/wave"));
    game.steps(3);
    assert_eq!(actors.map(|who| playing(&game, who)), numbers.map(Some));
    game.reload().expect("the save loads");
    game.steps(3);
    assert_eq!(actors.map(|who| playing(&game, who)), numbers.map(Some));
    game.steps(300);
    let fighters = actors.map(|who| game.last.get(who).and_then(|entity| entity.fighter));
    let is_held = fighters
        .iter()
        .flatten()
        .any(|fighter| fighter.lock.is_some());
    assert!(!is_held, "the move ends");
}
