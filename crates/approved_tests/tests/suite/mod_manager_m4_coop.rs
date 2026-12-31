//! Co-op with a profile that has a mod which needs Jedi Academy (plan
//! section 7.2). Such a profile has two lists of mods, one for a session with
//! Jedi Academy and one for a session without it. The host decides which of
//! the two the session plays.

use net::handshake::{Credentials, GameFingerprint, Refusal};
use net::link::Config as LinkConfig;
use net::session::msg::LevelRequest;
use net::session::{Client, ClientConfig, Server, ServerConfig, ServerEvent};
use net::wire::ClientModsSummary;
use net::{NetTime, Peer};

const HOST: Peer = Peer::Local(0);

/// The mods of one profile in one session: the digest of the game's files
/// with them, their rules edition, and whether one of them is client-only.
type Mods = (u8, u64, bool);

/// The host's mods with Jedi Academy, and without it.
const WITH: Mods = (1, 5, false);
const WITHOUT: Mods = (2, 0, false);

fn tsl(mods: Mods) -> GameFingerprint {
    GameFingerprint {
        game: "tsl".into(),
        digest: [mods.0; 32],
        groups: Vec::new(),
    }
}

/// The credentials of a player with `mods`. The player also sends `other`,
/// the mods of the profile in a session with Jedi Academy (`true`) or without
/// it (`false`).
fn credentials(name: &str, mods: Mods, other: Option<(bool, Mods)>) -> Credentials {
    let client_mods: &[String] = if mods.2 { &["look".into()] } else { &[] };
    let other = other.map(|(with, mods)| tsl(mods).of_mods(with, mods.1, mods.2));
    Credentials {
        build: "m4-coop-test".into(),
        rules_edition: mods.1,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: [tsl(mods)].into_iter().chain(other).collect(),
        name: name.into(),
        reconnect: None,
        client_mods: ClientModsSummary::from_ids(client_mods),
        target: Default::default(),
    }
}

/// Guests of a host with the mods `WITH` and `WITHOUT`, and whether each fits
/// a session with Jedi Academy and a session without it.
fn guests() -> Vec<(Credentials, bool, bool)> {
    let look = |mods: Mods| (mods.0, mods.1, true);
    vec![
        (
            credentials("the same profile", WITH, Some((false, WITHOUT))),
            true,
            true,
        ),
        (
            credentials("Jedi Academy off", WITHOUT, Some((true, WITH))),
            true,
            true,
        ),
        (credentials("no Jedi Academy", WITHOUT, None), false, true),
        (
            credentials("a client-only mod", look(WITH), Some((false, WITHOUT))),
            true,
            true,
        ),
        (
            credentials("other mods with it", (3, 5, false), Some((false, WITHOUT))),
            false,
            true,
        ),
        (
            credentials("other rules without it", WITH, Some((false, (2, 7, false)))),
            true,
            false,
        ),
        (
            credentials("other mods", (3, 5, false), Some((false, (4, 0, false)))),
            false,
            false,
        ),
    ]
}

/// The host compares the mods that a guest has in the session that the host
/// plays, whatever the guest's own profile says about Jedi Academy.
#[test]
fn the_host_checks_the_mods_of_its_own_session() {
    for (guest, with, without) in guests() {
        for (session, mods, fits) in [(true, WITH, with), (false, WITHOUT, without)] {
            let host = credentials("host", mods, None);
            let checked = Credentials::check_in_session(&host, &guest, true, session);
            let name = &guest.name;
            assert_eq!(checked.is_ok(), fits, "{name}, {session}: {checked:?}");
        }
    }
    // A session that allows no client-only mods also refuses one in the list
    // that the guest sends beside its own mods.
    let host = credentials("host", WITHOUT, None);
    for (look, fits) in [(false, true), (true, false)] {
        let guest = credentials("guest", WITH, Some((false, (2, 0, look))));
        let checked = Credentials::check_in_session(&host, &guest, false, false);
        assert_eq!(checked.is_ok(), fits, "{look}: {checked:?}");
    }
}

fn config(credentials: Credentials) -> ServerConfig {
    ServerConfig {
        seats: 8,
        rate: sim::TickRate::default(),
        every: 2,
        link: LinkConfig::loopback(),
        load_wait_us: 30_000_000,
        secret: [0x44; 32],
        join_key: None,
        credentials,
        stances: Vec::new(),
        collision: 0,
        quorum_percent: 100,
    }
}

/// A lobby with clients that joined it.
struct Lobby {
    server: Server,
    clients: Vec<(Peer, Client)>,
    now: NetTime,
    events: Vec<ServerEvent>,
}

impl Lobby {
    /// The lobby of a host with Jedi Academy and with both lists of mods.
    fn open(guests: impl IntoIterator<Item = Credentials>) -> Lobby {
        let [with, without] = [WITH, WITHOUT].map(|mods| credentials("host", mods, None));
        Lobby::of_host(true, with, Some(without), guests)
    }

    /// The lobby of a host that opens it with or without Jedi Academy
    /// (`ja_assets`) and plays `own`. After a switch the host plays `other`.
    fn of_host(
        ja_assets: bool,
        own: Credentials,
        other: Option<Credentials>,
        guests: impl IntoIterator<Item = Credentials>,
    ) -> Lobby {
        let mut server = Server::lobby(config(own));
        server.set_ja_assets(ja_assets);
        server.set_other_side(other);
        let clients = (guests.into_iter().enumerate())
            .map(|(at, guest)| {
                let client_config = ClientConfig {
                    link: LinkConfig::loopback(),
                    ..ClientConfig::default()
                };
                let nonce = at as u64 + 11;
                let client = Client::connect(guest, HOST, nonce, NetTime(0), client_config);
                (Peer::Local(at as u32 + 1), client.expect("a client"))
            })
            .collect();
        let mut lobby = Lobby {
            server,
            clients,
            now: NetTime(0),
            events: Vec::new(),
        };
        lobby.pump();
        lobby
    }

    fn pump(&mut self) {
        for _ in 0..40 {
            self.now = self.now.plus(8_000);
            for (peer, client) in &mut self.clients {
                while let Some((_, bytes)) = client.poll_transmit(self.now) {
                    self.server.receive(self.now, *peer, &bytes);
                }
            }
            while let Some((to, bytes)) = self.server.poll_transmit(self.now) {
                let client = self.clients.iter_mut().find(|(peer, _)| *peer == to);
                if let Some((_, client)) = client {
                    client.receive(self.now, HOST, &bytes);
                }
            }
            self.events
                .extend(std::iter::from_fn(|| self.server.poll_event()));
        }
    }

    /// The slot and the name of each player who joined the lobby.
    fn joined(&self) -> Vec<(usize, String)> {
        (self.events.iter())
            .filter_map(|event| match event {
                ServerEvent::LobbyJoined { slot, name } => Some((*slot, name.clone())),
                _ => None,
            })
            .collect()
    }

    /// The players who do not fit the session that the lobby is set to.
    fn refused(&self) -> Vec<String> {
        (self.joined().into_iter())
            .filter(|(slot, _)| self.server.slot_refusal(*slot).is_some())
            .map(|(_, name)| name)
            .collect()
    }
}

/// Review finding 1: a guest joins when it has the host's mods for one of the
/// two sessions. The host can switch the lobby, and the guests stay. The host
/// learns who cannot follow, and the game starts with everyone who can.
#[test]
fn a_lobby_switches_between_the_two_lists_of_the_host() {
    let guests = guests();
    // The guest with other mods in both sessions never joins.
    let named = |fits: fn(&(Credentials, bool, bool)) -> bool| -> Vec<String> {
        (guests.iter())
            .filter(|guest| fits(guest))
            .map(|(guest, ..)| guest.name.clone())
            .collect()
    };
    let can_join = named(|(_, with, without)| *with || *without);
    let not_with = named(|(_, with, without)| !with && *without);
    let not_without = named(|(_, with, without)| *with && !without);
    for start_with in [true, false] {
        let mut lobby = Lobby::open(guests.iter().map(|(guest, ..)| guest.clone()));
        let sorted = |mut names: Vec<String>| {
            names.sort();
            names
        };
        let joined = lobby.joined().into_iter().map(|(_, name)| name).collect();
        assert_eq!(sorted(joined), sorted(can_join.clone()));
        assert_eq!(sorted(lobby.refused()), sorted(not_with.clone()));
        lobby.server.switch_lobby(false);
        assert_eq!(sorted(lobby.refused()), sorted(not_without.clone()));
        lobby.server.switch_lobby(true);
        assert_eq!(sorted(lobby.refused()), sorted(not_with.clone()));
        lobby.server.switch_lobby(start_with);
        lobby.pump();
        let (mods, stays_out) = if start_with {
            (WITH, &not_with)
        } else {
            (WITHOUT, &not_without)
        };
        let level = approved_tests::arena();
        lobby.server.begin(
            lobby.now,
            config(credentials("host", mods, None)),
            LevelRequest::Stage(level.id()),
            &[],
        );
        lobby.pump();
        let playing = (lobby.events.iter())
            .filter_map(|event| match event {
                ServerEvent::Joined { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        let can_play = (can_join.iter())
            .filter(|name| !stays_out.contains(name))
            .cloned()
            .collect();
        assert_eq!(sorted(playing), sorted(can_play), "{start_with}");
    }
}

/// The guest names its client-only mods again when the lobby changes which of
/// them the guest plays. The host hears each new list once.
#[test]
fn the_lobby_hears_which_client_only_mods_a_guest_plays() {
    let mut lobby = Lobby::open([credentials("guest", WITH, Some((false, WITHOUT)))]);
    let lists: [&[&str]; 5] = [&["look"], &["look"], &["look", "hud"], &[], &[]];
    let owned = |list: &[&str]| -> Vec<String> { list.iter().map(|id| id.to_string()).collect() };
    for list in lists {
        lobby.clients[0].1.set_client_mods(&owned(list));
        lobby.pump();
    }
    let heard: Vec<Vec<String>> = (lobby.events.iter())
        .filter_map(|event| match event {
            ServerEvent::LobbyClientMods { mods, .. } => Some(mods.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(heard, [lists[0], lists[2], lists[3]].map(owned));
}

/// A guest with profiles of both games sends three lists of mods beside its
/// own, and the mods that a server without files of a game compares. They fit
/// the packet that asks to join.
#[test]
fn the_two_lists_fit_the_join_packet() {
    let mut guest = credentials("guest", WITH, None);
    let names = [
        "k1",
        "tsl",
        "ja",
        net::wire::STANCE_GAME,
        net::wire::SERVER_MODS,
    ];
    guest.games = (names.iter())
        .map(|name| GameFingerprint {
            game: (*name).into(),
            digest: [1; 32],
            groups: vec![("workshop/485537937/override".into(), [1; 32]); 8],
        })
        .collect();
    let lists = [(0, false), (1, true), (1, false)]
        .map(|(at, ja_assets)| guest.games[at].of_mods(ja_assets, 5, true));
    guest.games.extend(lists);
    assert_eq!(guest.games.len(), net::wire::MAX_GAMES);
    let connect = |guest: Credentials| {
        Client::connect(guest, HOST, 1, NetTime(0), ClientConfig::default()).map(|_| ())
    };
    connect(guest.clone()).expect("the lists fit");
    guest.games[0].game = "g".repeat(net::wire::MAX_GAME_NAME + 1);
    connect(guest).expect_err("a name over the limit");
}

/// The Start button of the host's lobby is grey while a guest cannot follow,
/// and its description names the guest and the reason.
#[test]
fn the_lobby_names_the_guest_who_cannot_follow() {
    use ui::screens::lobby::cannot_start;
    use ui::vm::LobbyView;
    let mia = || vec!["Mia".to_string()];
    let view = |host, ja_assets, missing_ja, other_mods| LobbyView {
        host,
        ja_assets,
        missing_ja,
        other_mods,
        ..LobbyView::default()
    };
    let cases = [
        (view(true, true, mia(), Vec::new()), Some("does not have")),
        (view(true, false, mia(), Vec::new()), None),
        (view(true, true, Vec::new(), mia()), Some("The mods of Mia")),
        (
            view(true, false, Vec::new(), mia()),
            Some("The mods of Mia"),
        ),
        (view(true, true, Vec::new(), Vec::new()), None),
        (view(false, true, mia(), mia()), None),
    ];
    for (at, (lobby, reason)) in cases.into_iter().enumerate() {
        let found = cannot_start(&lobby);
        assert_eq!(found.is_some(), reason.is_some(), "case {at}: {found:?}");
        if let (Some(found), Some(reason)) = (found, reason) {
            assert!(
                found.contains(reason) && found.contains("Mia"),
                "case {at}: {found}"
            );
        }
    }
}

/// When the mods for the host's session differ, the refusal names the files
/// that differ in the guest's own mods too. Without such files it names the
/// profile, so the guest reads that the mods differ.
#[test]
fn a_refusal_of_the_second_list_says_what_differs() {
    let host = credentials("host", WITHOUT, None);
    for (own, group) in [(WITHOUT, "profile"), ((3, 0, false), "override")] {
        let mut guest = credentials("guest", own, Some((false, (4, 0, false))));
        guest.games[0].groups = vec![("override".into(), [3; 32])];
        assert_eq!(
            Credentials::check_in_session(&host, &guest, true, false),
            Err(Refusal::GameData {
                game: "tsl".into(),
                groups: vec![group.into()],
            })
        );
    }
}

#[cfg(feature = "rig")]
mod game {
    use std::sync::Arc;

    use kjk_game::lobby_host::{sides, summarize};
    use kjk_game::net_join::{
        HostSession, JoinWay, ProfileMods, checked, join_ways, lobby_client_mods, way_for,
    };
    use kjk_game::play::{self, Guest};
    use kjk_game::profile::LoadedProfile;
    use kjk_game::stage::SessionAssets;
    use vfs::Game;
    use vfs::profile::{JediAcademy, Profile};

    use super::super::mod_manager_m1::{Temp, game_profiles::modded_rules};
    use super::super::mod_manager_m4::JA_ASSETS;
    use super::super::mod_manager_m4::game::{empty_jedi_academy, options, profile};
    use super::*;

    /// The state of Jedi Academy in a session with it (`on`) or without it.
    fn state(on: bool) -> JediAcademy {
        if on {
            JediAcademy::On
        } else {
            JediAcademy::Off
        }
    }

    /// Both lists of `profile`, the one that the profile asks for first. The
    /// first digest is for its files with Jedi Academy and the second one is
    /// for its files without it.
    fn lists(temp: &Temp, profile: Profile, digests: [u8; 2]) -> Vec<ProfileMods> {
        let own = LoadedProfile::from_profile_here(profile, Some(&temp.0), JediAcademy::On);
        let own = Arc::new(own.expect("loads the profile"));
        let on = own.jedi_academy.is_on();
        [on, !on]
            .into_iter()
            .map(|on| {
                let loaded = (own.with_jedi_academy(state(on))).expect("solves the mods");
                let mut data = tsl((digests[usize::from(!on)], 0, false));
                data.game = loaded.profile.game.key().into();
                ProfileMods {
                    client_mods: loaded.client_only_mods(),
                    data: Some(data),
                    loaded,
                }
            })
            .collect()
    }

    /// The number of the way that a host of `session` takes first.
    fn accepted(ways: &[JoinWay], host: &Credentials, session: bool) -> Option<usize> {
        ways.iter().position(|way| {
            let guest = Credentials {
                rules_edition: way.rules.handshake_edition(),
                games: way.data.clone(),
                client_mods: ClientModsSummary::from_ids(&way.client_mods),
                ..host.clone()
            };
            Credentials::check_in_session(host, &guest, true, session).is_ok()
        })
    }

    /// Review findings 1 and 3: a guest joins a host with the same profile
    /// whatever the two profiles say about Jedi Academy, and plays the mods
    /// of the host's session. The guest also has an active KOTOR profile,
    /// which a KOTOR II host may take first.
    #[test]
    fn a_guest_plays_the_list_of_the_hosts_session() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("coop-lists");
        let mods = [("sabers", JA_ASSETS)];
        let digests = [1, 2];
        for own in [None, Some(true), Some(false)] {
            let mut k1 = Profile::stock("KOTOR", Game::Kotor1);
            k1.foundation.combat_mode = Some("ja".into());
            let k1 = lists(&temp, k1, [8, 8]).remove(0);
            let tsl_lists = lists(&temp, profile(&temp.0, &mods, own), digests);
            let data = vec![k1.data.clone(), tsl_lists[0].data.clone()];
            let profiles = [vec![k1], tsl_lists];
            let ways = join_ways(&profiles, data.into_iter().flatten().collect());
            assert_eq!(ways.len(), 4);
            for session in [true, false] {
                let host = |digest| credentials("host", (digest, 0, false), None);
                let host = Credentials {
                    rules_edition: ways[0].rules.handshake_edition(),
                    ..host(digests[usize::from(!session)])
                };
                let took = accepted(&ways, &host, session).expect("the host takes a way");
                // The host names its game, or it plays the proving ground.
                for announced in [Some(Game::Kotor2), None] {
                    let took = if announced.is_some() { took } else { 1 };
                    let plays = HostSession {
                        game: announced,
                        ja_assets: session,
                        allow_client_mods: true,
                    };
                    let way = way_for(&ways, &plays, took);
                    assert!(checked(&ways, way, &plays, took), "{own:?} {session}");
                    let loaded = ways[way].profile.as_ref().expect("a profile");
                    assert_eq!(loaded.profile.game, Game::Kotor2);
                    let loads: Vec<&str> = (loaded.solved_mods.iter())
                        .map(|solved| solved.manifest.id.as_str())
                        .collect();
                    let expected: &[&str] = if session { &["sabers"] } else { &[] };
                    assert_eq!(loads, expected, "{own:?} {session} {announced:?}");
                    // The guest plays only what the host compared. A list
                    // beside the way that the host took may not get other
                    // rules, and no list may get a client-only mod that the
                    // host does not allow.
                    let mut other = ways.clone();
                    other[way].rules = modded_rules();
                    assert_eq!(checked(&other, way, &plays, took), way == took);
                    let mut other = ways.clone();
                    other[way].client_mods = vec!["look".into()];
                    let strict = HostSession {
                        allow_client_mods: false,
                        ..plays
                    };
                    assert!(!checked(&other, way, &strict, took));
                }
                // A host with other files refuses every way.
                let stranger = Credentials {
                    games: vec![tsl((9, 0, false))],
                    ..host
                };
                assert_eq!(accepted(&ways, &stranger, session), None);
            }
        }
    }

    /// A list of mods without a second one, with the client-only mods
    /// `client_mods`.
    fn single(temp: &Temp, game: Game, digest: u8, client_mods: &[&str]) -> ProfileMods {
        ProfileMods {
            client_mods: client_mods.iter().map(|id| id.to_string()).collect(),
            ..lists(temp, Profile::stock("Test", game), [digest; 2]).remove(0)
        }
    }

    /// Second review, findings 1 and 4: the guest plays only mods that the
    /// host compared for its own game. The mods of the guest's profile of the
    /// other game never count. The host plays KOTOR II without mods.
    #[test]
    fn a_guest_plays_only_mods_that_the_host_compared() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("coop-compared");
        let stock = || tsl((2, 0, false));
        // The guest's profile turns Jedi Academy off. Its mod that needs Jedi
        // Academy changes the files of the game.
        let sabers = || {
            let profile = profile(&temp.0, &[("sabers", JA_ASSETS)], Some(false));
            lists(&temp, profile, [1, 2])
        };
        let look = || vec![single(&temp, Game::Kotor1, 8, &["look"])];
        // Each case: the guest's profiles, whether the host plays with Jedi
        // Academy, the way that the host takes, the way that the guest would
        // play, and whether the guest can play it.
        let cases = [
            ("paused mod, with", vec![sabers()], true, 2, 1, false),
            ("paused mod, without", vec![sabers()], false, 0, 0, true),
            ("other game, with", vec![look()], true, 0, 1, true),
            ("other game, without", vec![look()], false, 0, 1, true),
            ("both, without", vec![look(), sabers()], false, 0, 1, true),
            ("both, with", vec![look(), sabers()], true, 3, 2, false),
        ];
        for (case, profiles, session, took, plays, agrees) in cases {
            let ways = join_ways(&profiles, vec![stock()]);
            let host = Credentials {
                rules_edition: rules::RuleBook::defaults().handshake_edition(),
                ..credentials("host", (2, 0, false), None)
            };
            assert_eq!(accepted(&ways, &host, session), Some(took), "{case}");
            let host = HostSession {
                game: Some(Game::Kotor2),
                ja_assets: session,
                allow_client_mods: true,
            };
            assert_eq!(way_for(&ways, &host, took), plays, "{case}");
            assert_eq!(checked(&ways, plays, &host, took), agrees, "{case}");
        }
    }

    /// Second review, finding 2: a host with Jedi Academy can switch its lobby
    /// to Classic KOTOR, also when no mod of the host needs Jedi Academy. A
    /// guest who fits only the session without Jedi Academy can join before
    /// the switch.
    #[test]
    fn a_host_without_jedi_academy_mods_shows_both_sessions() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("coop-sides");
        let hosts = [
            None,
            Some(profile(&temp.0, &[("look", "")], None)),
            Some(profile(&temp.0, &[("sabers", JA_ASSETS)], None)),
        ];
        for (at, host) in hosts.into_iter().enumerate() {
            let host = host.map(|profile| {
                let loaded =
                    LoadedProfile::from_profile_here(profile, Some(&temp.0), JediAcademy::On);
                Arc::new(loaded.expect("loads the profile"))
            });
            for ja_assets in [true, false] {
                let side = |loaded: Option<&LoadedProfile>| {
                    let sabers = loaded.is_some_and(|loaded| {
                        (loaded.solved_mods.iter()).any(|solved| solved.manifest.id == "sabers")
                    });
                    Ok(credentials(
                        "host",
                        if sabers { WITH } else { WITHOUT },
                        None,
                    ))
                };
                // A host without Jedi Academy has only the second list.
                let host = (host.as_ref())
                    .map(|loaded| loaded.with_jedi_academy(state(ja_assets)))
                    .transpose()
                    .expect("solves the mods");
                let (own, other) = sides(host.as_ref(), ja_assets, side).expect("the sides");
                let guest = credentials("guest", (9, 5, false), Some((false, WITHOUT)));
                let mut lobby = Lobby::of_host(ja_assets, own, other, [guest]);
                assert_eq!(lobby.joined().len(), 1, "host {at}, {ja_assets}");
                assert_eq!(lobby.refused().len(), usize::from(ja_assets));
                lobby.server.switch_lobby(false);
                assert!(lobby.refused().is_empty(), "host {at}, {ja_assets}");
            }
        }
    }

    /// Second review, finding 9: the lobby shows the client-only mods that
    /// the guest plays in the lobby's own session. The host may have taken
    /// the mods of the guest's other game.
    #[test]
    fn the_lobby_shows_the_client_only_mods_of_its_session() {
        use session::lobby::{Collision, Lobby};
        approved_tests::init_stage_plugins();
        let temp = Temp::new("coop-names");
        let mut sabers = lists(
            &temp,
            profile(&temp.0, &[("sabers", JA_ASSETS)], None),
            [1, 2],
        );
        sabers[0].client_mods = vec!["sabers".into()];
        let k1 = vec![single(&temp, Game::Kotor1, 8, &["look"])];
        let ways = join_ways(&[k1, sabers], vec![tsl((1, 0, false))]);
        // The lobby has no game while the host is choosing a save.
        let cases: [(Option<Game>, bool, &[&str]); 5] = [
            (None, true, &[]),
            (Some(Game::Kotor1), true, &["look"]),
            (Some(Game::Kotor1), false, &["look"]),
            (Some(Game::Kotor2), true, &["sabers"]),
            (Some(Game::Kotor2), false, &[]),
        ];
        for (game, ja_assets, names) in cases {
            let mut lobby = Lobby::new("host".into(), "ja".into(), Collision::default());
            lobby.summary = game.map(|game| summarize(None, None, None, game, None).0);
            lobby.ja_assets = ja_assets;
            for accepted in 0..ways.len() {
                let found = lobby_client_mods(&ways, &lobby, accepted);
                let found = found.map(|mods| mods.iter().map(String::as_str).collect::<Vec<_>>());
                let names = game.map(|_| names.to_vec());
                assert_eq!(found, names, "{game:?} {ja_assets} {accepted}");
            }
        }
    }

    /// Review finding 2: a guest on a stage that is no module follows the
    /// host. `jedi_academy = false` in the guest's profile counts only in the
    /// guest's own session. The folder for Jedi Academy is empty, so a
    /// session that reads Jedi Academy fails.
    #[test]
    fn a_guest_follows_the_host_on_every_stage() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("coop-guest-stage");
        let discovery = empty_jedi_academy(&temp);
        let off = LoadedProfile::from_profile_here(
            profile(&temp.0, &[], Some(false)),
            Some(&temp.0),
            JediAcademy::On,
        );
        let off = Arc::new(off.expect("loads the profile"));
        let guest = |players| Some(Guest { players });
        let cases = [
            (None, false, false),
            (guest(None), false, true),
            (guest(Some(2)), false, true),
            (guest(None), true, false),
        ];
        for (guest, force_stand_in, reads) in cases {
            let options = play::Options {
                force_stand_in,
                ..options(Arc::clone(&off))
            };
            let failed = play::load_for(&discovery, &options, guest, false).err();
            assert_eq!(failed.is_some(), reads, "{guest:?}: {failed:?}");
        }
    }

    /// Review finding 8: a headless session without Jedi Academy plays
    /// Classic KOTOR on the stand-in animations, without the mods that need
    /// Jedi Academy.
    #[test]
    fn a_headless_session_follows_the_choice_about_jedi_academy() {
        approved_tests::init_stage_plugins();
        let temp = Temp::new("coop-headless");
        let discovery = empty_jedi_academy(&temp);
        let loaded = profile(&temp.0, &[("sabers", JA_ASSETS)], Some(false));
        let loaded = LoadedProfile::from_profile_here(loaded, Some(&temp.0), JediAcademy::On);
        let loaded = Arc::new(loaded.expect("loads the profile"));
        for ja_assets in [false, true] {
            let assets = SessionAssets::new(&discovery, Some(&loaded), ja_assets);
            let assets = assets.expect("the session's assets");
            let mods = assets
                .profile
                .as_ref()
                .map(|loaded| loaded.solved_mods.len());
            assert_eq!(mods, Some(usize::from(ja_assets)));
            let modes = approved_tests::combat_modes();
            let stage = assets.stage(&discovery, "course", None, (2, 1), &modes);
            let level = stage.expect("the proving ground").level;
            assert_eq!(level.odyssey_only(), !ja_assets);
        }
    }
}
