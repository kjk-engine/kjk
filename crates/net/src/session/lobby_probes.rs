//! The co-op lobby on the wire (`kjk net probes`): each lobby message read
//! back as written, and a host's lobby with real clients joined to it by
//! hand, in virtual time.

use ::session::lobby::probes::usual;
use ::session::lobby::{LobbyCharacter, LobbyPc, Pick, Playing};
use sim::{Level, Seat, SimWorld, TickInput, TickRate};

use super::client::{Client, ClientConfig, ClientEvent};
use super::msg::{LevelRequest, Message};
use super::server::{Server, ServerConfig, ServerEvent};
use crate::handshake::{self, Credentials, Refusal};
use crate::link::Config;
use crate::probes::Probes;
use crate::{NetTime, Peer};

const HOST: Peer = Peer::Local(0);
const BUILD: &str = "lobby-probe";
/// A step of virtual time between pumps: 10 ms.
const STEP_US: u64 = 10_000;
/// The reason the host's game gives when its player leaves the lobby.
const CLOSED: &str = "The host closed the lobby.";

fn credentials(name: &str, build: &str) -> Credentials {
    Credentials {
        build: build.to_string(),
        rules_edition: 0,
        combat_modes: Vec::new(),
        sync_capable: false,
        games: Vec::new(),
        name: name.to_string(),
        reconnect: None,
        client_mods: crate::wire::ClientModsSummary::default(),
        target: Default::default(),
        player: 0,
    }
}

fn config(seats: u8) -> ServerConfig {
    ServerConfig {
        seats,
        rate: TickRate::default(),
        every: 2,
        link: Config::default(),
        load_wait_us: 1_000_000,
        secret: [7; 32],
        join_key: None,
        credentials: credentials("host", BUILD),
        stances: Vec::new(),
        collision: 1,
        quorum_percent: 100,
    }
}

/// The host's own player, in the host's process. Its seat is slot 0, so
/// guests take slots 1 and 2.
const HOST_PLAYER: Peer = Peer::Local(99);

/// A lobby server of three slots, the first kept for the host's player.
fn lobby_server() -> Server {
    let mut server = Server::lobby(config(3));
    server.in_process(HOST_PLAYER);
    server
}

/// A host's lobby of three slots and the guests joined to it by hand.
struct Room {
    server: Option<Server>,
    guests: Vec<(Peer, Client)>,
    now: NetTime,
    /// Each guest's events so far, by its index.
    seen: Vec<Vec<ClientEvent>>,
    /// The host's events so far.
    events: Vec<ServerEvent>,
    /// The guests, by index, whose datagrams are lost both ways: a lost
    /// connection.
    silent: Vec<usize>,
    /// The world the session began in, once it did.
    start: Option<sim::Snapshot>,
}

impl Room {
    fn new() -> Room {
        Room {
            server: Some(lobby_server()),
            guests: Vec::new(),
            now: NetTime(0),
            seen: Vec::new(),
            events: Vec::new(),
            silent: Vec::new(),
            start: None,
        }
    }

    /// A guest named `name` of build `build` starts joining.
    fn join(&mut self, name: &str, build: &str) -> usize {
        let at = Peer::Local(self.guests.len() as u32 + 1);
        self.join_from(at, credentials(name, build))
    }

    /// A player with `credentials` starts joining from `at`.
    fn join_from(&mut self, at: Peer, credentials: Credentials) -> usize {
        let mut client = Client::connect(
            credentials,
            HOST,
            u64::from(self.guests.len() as u32) + 11,
            self.now,
            ClientConfig::default(),
        )
        .unwrap_or_else(|error| panic!("a lobby probe's client: {error:?}"));
        if at == HOST_PLAYER {
            client.in_process();
        }
        self.guests.push((at, client));
        self.seen.push(Vec::new());
        self.guests.len() - 1
    }

    /// The host's own player joins from its peer in the host's process.
    fn host_joins(&mut self) -> usize {
        self.join_from(HOST_PLAYER, credentials("host", BUILD))
    }

    /// Guest `index` comes back from a new address with the reconnect
    /// token its welcome gave it.
    fn rejoin(&mut self, index: usize) -> usize {
        let token = self.welcome(index).map(|welcome| welcome.token);
        let at = Peer::Local(self.guests.len() as u32 + 1);
        let credentials = Credentials {
            reconnect: token,
            ..credentials("again", BUILD)
        };
        self.join_from(at, credentials)
    }

    /// The last welcome guest `index` was given.
    fn welcome(&self, index: usize) -> Option<super::msg::Welcome> {
        self.seen[index].iter().rev().find_map(|event| match event {
            ClientEvent::Welcome(welcome) => Some(*welcome),
            _ => None,
        })
    }

    /// The seat guest `index` was last welcomed into.
    fn seat(&self, index: usize) -> Option<u8> {
        self.welcome(index).map(|welcome| welcome.seat.0)
    }

    /// The host's own player's moves between seats so far, as (from, to).
    fn moves(&self) -> Vec<(u8, u8)> {
        (self.events.iter())
            .filter_map(|event| match event {
                ServerEvent::Moved { peer, from, to } if *peer == HOST_PLAYER => {
                    Some((from.0, to.0))
                }
                _ => None,
            })
            .collect()
    }

    /// Moves datagrams both ways for `steps` steps of virtual time. Without
    /// a server, what the guests send is lost.
    fn pump(&mut self, steps: usize) {
        for _ in 0..steps {
            self.now = self.now.plus(STEP_US);
            let now = self.now;
            for (index, (at, client)) in self.guests.iter_mut().enumerate() {
                while let Some((_, bytes)) = client.poll_transmit(now) {
                    if let Some(server) = self
                        .server
                        .as_mut()
                        .filter(|_| !self.silent.contains(&index))
                    {
                        server.receive(now, *at, &bytes);
                    }
                }
                while let Some(event) = client.poll_event() {
                    self.seen[index].push(event);
                }
            }
            let Some(server) = &mut self.server else {
                continue;
            };
            while let Some((to, bytes)) = server.poll_transmit(now) {
                let silent = &self.silent;
                if let Some((_, client)) = (self.guests.iter_mut().enumerate())
                    .find(|(index, (at, _))| *at == to && !silent.contains(index))
                    .map(|(_, guest)| guest)
                {
                    client.receive(now, HOST, &bytes);
                }
            }
            while let Some(event) = server.poll_event() {
                self.events.push(event);
            }
        }
    }

    fn server(&mut self) -> &mut Server {
        self.server
            .as_mut()
            .unwrap_or_else(|| panic!("the lobby probe's server"))
    }

    /// The last lobby state guest `index` was sent, with its slot.
    fn last_lobby(&self, index: usize) -> Option<(u8, ::session::lobby::Lobby)> {
        self.seen[index].iter().rev().find_map(|event| match event {
            ClientEvent::LobbyState { slot, lobby } => Some((*slot, (**lobby).clone())),
            _ => None,
        })
    }

    /// Guest `index`'s events, each by a short name, in order.
    fn names(&self, index: usize) -> Vec<&'static str> {
        (self.seen[index].iter())
            .filter_map(|event| match event {
                ClientEvent::Accepted { .. } => Some("accepted"),
                ClientEvent::LobbyState { .. } => Some("lobby"),
                ClientEvent::Starting => Some("start"),
                ClientEvent::Welcome(_) => Some("welcome"),
                ClientEvent::Closed(_) => Some("closed"),
                ClientEvent::Ended(_) => Some("ended"),
                _ => None,
            })
            .collect()
    }

    /// The host's world is loaded: the lobby ends in the arena, each slot
    /// in the seat of its number.
    fn begin(&mut self) {
        self.begin_with(&[]);
    }

    /// The host's world is loaded: the lobby ends in the arena, each slot
    /// in the seat `seats` gives it.
    fn begin_with(&mut self, seats: &[(usize, Seat)]) {
        let now = self.now;
        let mut world = SimWorld::new(sim::determinism::Setup::pinned().world, Level::arena())
            .unwrap_or_else(|error| panic!("the determinism world: {error}"));
        let snapshot = world.snapshot();
        let server = self.server();
        server.begin(
            now,
            config(3),
            LevelRequest::Stage(Level::arena().id()),
            seats,
        );
        server.stepped(now, &TickInput::default(), &snapshot);
        self.start = Some(snapshot);
    }

    /// The host installs the proving ground, as a module change or the
    /// reload after the party fell does: the session goes on with its
    /// connections.
    fn install(&mut self) -> Option<()> {
        let now = self.now;
        let ground = sim::determinism::proving_ground();
        let mut world = SimWorld::from_snapshot(self.start.as_ref()?, Level::arena()).ok()?;
        let after = world.install(ground.clone(), None).ok()?;
        let announcement = sim::Announcement::new(&ground, None, &after)?;
        let server = self.server();
        server.installing(super::msg::InstallRequest {
            game: "kjk".into(),
            module: sim::determinism::GROUND.into(),
            arrival: String::new(),
            seats: 3,
            players: 3,
        });
        server.installed(now, announcement, &after);
        Some(())
    }

    /// Each connection's seat on the host, by its peer.
    fn seats(&mut self) -> Vec<(Peer, u8)> {
        let mut seats: Vec<(Peer, u8)> = (self.server().stats().connections.iter())
            .map(|connection| (connection.peer, connection.seat.0))
            .collect();
        seats.sort();
        seats
    }
}

/// Each message read back as it was written.
fn round_trips(probes: &mut Probes) {
    let mut lobby = usual(2);
    let sample_char = LobbyCharacter {
        class: 0,
        female: true,
        portrait: "po_pfhc01".into(),
        abilities: [14, 14, 12, 12, 10, 12],
        skills: [2, 0, 0, 0, 2, 0, 0, 0],
        name: "Kira".into(),
        feats: vec![11],
        class_name: b"Soldier".to_vec(),
    };
    lobby.set_multi_pc(
        true,
        true,
        vec![LobbyPc {
            slot: 1,
            name: b"SavedP2".to_vec(),
            class: b"Scout".to_vec(),
            level: 3,
            portrait: "po_pmhc02".into(),
            owner: "Mia".into(),
            player: sim::PlayerId(41),
        }],
    );
    lobby.submit_character(1, sample_char.clone());
    let messages = [
        (
            "lobby",
            Message::Lobby {
                slot: 2,
                lobby: Box::new(lobby),
            },
        ),
        (
            "choose a companion",
            Message::Choose {
                pick: Pick::Companion(7),
                swap: true,
            },
        ),
        (
            "choose the main character",
            Message::Choose {
                pick: Pick::Hero,
                swap: true,
            },
        ),
        (
            "choose a saved Co-PC",
            Message::Choose {
                pick: Pick::CustomPc(1),
                swap: false,
            },
        ),
        (
            "choose a new Co-PC",
            Message::Choose {
                pick: Pick::NewPc,
                swap: false,
            },
        ),
        (
            "submit character",
            Message::SubmitCharacter(Box::new(sample_char)),
        ),
        ("creating on", Message::Creating(true)),
        ("creating off", Message::Creating(false)),
        ("ready", Message::Ready(true)),
        ("not ready", Message::Ready(false)),
        ("start", Message::Start),
        ("closed", Message::Closed(CLOSED.to_string())),
    ];
    for (name, message) in messages {
        let bytes = message.to_bytes();
        let back = Message::decode(&bytes);
        probes.check(
            &format!("lobby wire: {name}"),
            "the message reads back as it was written",
            back.as_ref() == Ok(&message),
            format!("{} bytes", bytes.len()),
        );
    }
}

/// Two guests join, choose and mark Ready, and the host starts the game.
fn gathering(probes: &mut Probes) {
    let mut room = Room::new();
    let (a, b) = (room.join("Mia", BUILD), room.join("Kalle", BUILD));
    room.pump(20);
    let joined: Vec<(usize, String)> = (room.events.iter())
        .filter_map(|event| match event {
            ServerEvent::LobbyJoined { slot, name, .. } => Some((*slot, name.clone())),
            _ => None,
        })
        .collect();
    let lobby = usual(2);
    room.server().send_lobby(&lobby);
    room.pump(10);
    let sent = [room.last_lobby(a), room.last_lobby(b)];
    probes.check(
        "lobby: guests join into the lobby",
        "each guest takes a slot, receives the lobby with its own slot, and is not welcomed",
        joined.len() == 2
            && sent[0]
                .as_ref()
                .is_some_and(|(slot, got)| *slot == 1 && *got == lobby)
            && sent[1].as_ref().is_some_and(|(slot, _)| *slot == 2)
            && room.names(a) == ["accepted", "lobby"],
        format!("joined {joined:?}; the first guest saw {:?}", room.names(a)),
    );

    // Both guests ask for one companion in the same step, then mark Ready.
    room.guests[a].1.choose(Pick::Companion(2), false);
    room.guests[b].1.choose(Pick::Companion(2), false);
    room.guests[b].1.ready(true);
    let before = room.events.len();
    room.pump(10);
    let asked: Vec<&ServerEvent> = (room.events[before..].iter())
        .filter(|event| {
            matches!(
                event,
                ServerEvent::LobbyChoose { .. } | ServerEvent::LobbyReady { .. }
            )
        })
        .collect();
    probes.check(
        "lobby: requests reach the host in order",
        "two Choose requests for one companion and a Ready mark reach the host as events, in the order sent",
        asked
            == [
                &ServerEvent::LobbyChoose {
                    slot: 1,
                    pick: Pick::Companion(2),
                    swap: false,
                },
                &ServerEvent::LobbyChoose {
                    slot: 2,
                    pick: Pick::Companion(2),
                    swap: false,
                },
                &ServerEvent::LobbyReady { slot: 2, on: true },
            ],
        format!("{asked:?}"),
    );

    // The host applies the requests in the order they came, as its game
    // does, and sends the lobby again.
    let mut answered = lobby.clone();
    for event in &asked {
        match **event {
            ServerEvent::LobbyChoose { slot, pick, swap } => {
                answered.choose(slot, pick, swap);
            }
            ServerEvent::LobbyReady { slot, on } => answered.ready(slot, on),
            _ => {}
        }
    }
    room.server().send_lobby(&answered);
    room.pump(10);
    let seen = [room.last_lobby(a), room.last_lobby(b)];
    let playing = |seen: &Option<(u8, ::session::lobby::Lobby)>| {
        seen.as_ref()
            .map(|(slot, lobby)| lobby.playing(usize::from(*slot)))
    };
    probes.check(
        "lobby: a guest sees its own slot change",
        "the first guest to ask gets the companion and sees it in its own slot; the second keeps its companion; both see the same lobby",
        playing(&seen[0]) == Some(Some(::session::lobby::Playing::Companion(2)))
            && playing(&seen[1]) == Some(lobby.playing(2))
            && seen[0].as_ref().map(|(_, lobby)| lobby) == seen[1].as_ref().map(|(_, lobby)| lobby),
        format!("{:?} and {:?}", playing(&seen[0]), playing(&seen[1])),
    );

    room.server().start();
    room.pump(10);
    room.begin();
    room.pump(20);
    let order = room.names(a);
    let start = order.iter().position(|name| *name == "start");
    let welcome = order.iter().position(|name| *name == "welcome");
    probes.check(
        "lobby: Start comes before the welcome",
        "after Start a guest is welcomed into its seat once the host's world is loaded",
        start.is_some() && welcome.is_some() && start < welcome && !room.server().in_lobby(),
        format!("{order:?}"),
    );
}

/// A guest who leaves the lobby frees the slot, and a guest who leaves as
/// the host presses Start gets no seat.
fn leaving(probes: &mut Probes) {
    let mut room = Room::new();
    let (a, b) = (room.join("Mia", BUILD), room.join("Kalle", BUILD));
    room.pump(20);
    let now = room.now;
    room.guests[b].1.leave(now, Refusal::Left);
    room.pump(10);
    let left = room.events.contains(&ServerEvent::LobbyLeft { slot: 2 });
    probes.check(
        "lobby: a guest who leaves frees the slot",
        "the host is told that slot 2 left",
        left,
        format!("{:?}", room.events),
    );

    let now = room.now;
    room.guests[a].1.leave(now, Refusal::Left);
    room.server().start();
    room.pump(10);
    room.begin();
    room.pump(10);
    let seated = room.server().stats().connections.len();
    let joined = (room.events.iter()).any(|event| matches!(event, ServerEvent::Joined { .. }));
    probes.check(
        "lobby: a guest who leaves at Start gets no seat",
        "the session begins with no guest connection and no guest welcomed",
        seated == 0 && !joined,
        format!("{seated} connections"),
    );
}

/// The host closes the lobby: each guest is told why.
fn closing(probes: &mut Probes) {
    let mut room = Room::new();
    let a = room.join("Mia", BUILD);
    room.pump(20);
    let now = room.now;
    room.server().close_lobby(now, CLOSED);
    room.pump(10);
    let reason = room.seen[a].iter().find_map(|event| match event {
        ClientEvent::Closed(reason) => Some(reason.clone()),
        _ => None,
    });
    probes.check(
        "lobby: closing tells each guest why",
        "the guest receives Closed with the host's reason",
        reason.as_deref() == Some(CLOSED),
        format!("{:?}", room.names(a)),
    );
}

/// A guest of another build is refused as today, and a guest who asks
/// before the host's lobby exists enters it once the lobby opens.
fn arriving(probes: &mut Probes) {
    let mut room = Room::new();
    let old = room.join("Old", "an older build");
    room.pump(20);
    let refused = room.seen[old].iter().find_map(|event| match event {
        ClientEvent::Ended(why) => Some(why.clone()),
        _ => None,
    });
    probes.check(
        "lobby: another build is refused",
        "a guest on another build is refused with the build mismatch, before the lobby",
        matches!(refused, Some(Refusal::Build { .. })) && room.last_lobby(old).is_none(),
        format!("{refused:?}"),
    );

    let mut room = Room::new();
    room.server = None;
    let early = room.join("Early", BUILD);
    // Three seconds of retries with nobody answering: the host is still
    // checking its game data.
    room.pump(300);
    room.server = Some(lobby_server());
    room.pump(20);
    room.server().send_lobby(&usual(1));
    room.pump(10);
    probes.check(
        "lobby: a guest who asked early enters",
        "a guest whose handshake started before the lobby existed, within the handshake's retry window, enters the lobby",
        handshake::GIVE_UP_US > 3_000_000 && room.last_lobby(early).is_some(),
        format!("{:?}", room.names(early)),
    );
}

/// A host made without a lobby (the command line's `kjk host`, the duo
/// task and the chain) welcomes a guest at once and sends no lobby.
fn without_lobby(probes: &mut Probes) {
    let mut room = Room::new();
    let mut world = SimWorld::new(sim::determinism::Setup::pinned().world, Level::arena())
        .unwrap_or_else(|error| panic!("the determinism world: {error}"));
    let mut server = Server::new(config(3), LevelRequest::Stage(Level::arena().id()));
    server.in_process(HOST_PLAYER);
    server.stepped(NetTime(0), &TickInput::default(), &world.snapshot());
    room.server = Some(server);
    let guest = room.join("Mia", BUILD);
    room.pump(20);
    let names = room.names(guest);
    probes.check(
        "lobby: a host without a lobby welcomes at once",
        "a guest of a host made without a lobby is welcomed and is sent no lobby",
        !room.server().in_lobby() && names.contains(&"welcome") && !names.contains(&"lobby"),
        format!("{names:?}"),
    );
}

/// The lobby's seats when Mia (slot 1) plays the main character: Mia in the
/// first seat, the host (slot 0) in the second, Kalle (slot 2) in the third.
const MIA_LEADS: [(usize, Seat); 3] = [(0, Seat(1)), (1, Seat(0)), (2, Seat(2))];

/// A room where Mia plays the main character: Mia and Kalle joined, the
/// game began with `MIA_LEADS`, and the host's own player connected. Mia's
/// and the host's player's indices.
fn mia_leads() -> (Room, usize, usize) {
    let mut room = Room::new();
    let mia = room.join("Mia", BUILD);
    room.join("Kalle", BUILD);
    room.pump(20);
    room.server().start();
    room.pump(10);
    room.begin_with(&MIA_LEADS);
    room.pump(20);
    let host = room.host_joins();
    room.pump(20);
    (room, mia, host)
}

/// A guest who plays the main character sits in the first seat, and the
/// host's own player takes the seat the lobby gave it.
fn hero_seats(probes: &mut Probes) {
    let (room, mia, host) = mia_leads();
    let seats = [room.seat(mia), room.seat(1), room.seat(host)];
    probes.check(
        "lobby: the main character's guest takes the first seat",
        "Mia, who plays the main character, is welcomed into seat 0, Kalle into seat 2, and the host's own player into seat 1",
        seats == [Some(0), Some(2), Some(1)] && room.moves().is_empty(),
        format!("seats {seats:?}, moves {:?}", room.moves()),
    );
}

/// The seats a lobby gave stay the session's: after an install (a module
/// change, or the reload after the party fell) Mia still has the first seat
/// and the host's own player the second. A new session on a save made then
/// (a host loading it alone, or hosting it again) seats the host's player
/// first: the save keeps no seats.
fn hero_for_the_session(probes: &mut Probes) {
    let (mut room, ..) = mia_leads();
    let before = room.seats();
    let installed = room.install();
    room.pump(100);
    let after = room.seats();
    let mut alone = Room::new();
    let mut world = SimWorld::new(sim::determinism::Setup::pinned().world, Level::arena())
        .unwrap_or_else(|error| panic!("the determinism world: {error}"));
    let mut server = Server::new(config(3), LevelRequest::Stage(Level::arena().id()));
    server.in_process(HOST_PLAYER);
    server.stepped(NetTime(0), &TickInput::default(), &world.snapshot());
    alone.server = Some(server);
    let host = alone.host_joins();
    alone.pump(20);
    let mia = (Peer::Local(1), 0);
    let ok = installed.is_some()
        && before.contains(&mia)
        && before.contains(&(HOST_PLAYER, 1))
        && after == before
        && room.moves().is_empty()
        && alone.seat(host) == Some(0);
    probes.check(
        "lobby: the seats last the whole session",
        "after an install Mia keeps the first seat and the host's player the second; a session made anew seats the host's player first",
        ok,
        format!(
            "before {before:?}, after {after:?}, installed {}, the new session's host in {:?}",
            installed.is_some(),
            alone.seat(host)
        ),
    );
}

/// Seconds of virtual time, as pump steps.
fn seconds(seconds: u64) -> usize {
    (seconds * 1_000_000 / STEP_US) as usize
}

/// A guest leaves at the same step the host starts: the session begins
/// with the host's own player in the first seat.
fn hero_leaves_at_start(probes: &mut Probes) {
    let mut room = Room::new();
    let mia = room.join("Mia", BUILD);
    room.pump(20);
    let now = room.now;
    room.guests[mia].1.leave(now, Refusal::Left);
    room.server().start();
    room.pump(10);
    room.begin_with(&[(0, Seat(1)), (1, Seat(0))]);
    room.pump(20);
    let host = room.host_joins();
    room.pump(20);
    probes.check(
        "lobby: the main character's guest leaves at Start",
        "the guest who was to play the main character left as the host started, so the host's own player takes the first seat",
        room.seat(host) == Some(0),
        format!("the host's player in seat {:?}", room.seat(host)),
    );
}

/// What becomes of the first seat when its player goes: (the check's name,
/// what it wants, what happens to Mia, the seconds that pass after, whether
/// she comes back with her token, the host's moves wanted, and the seat
/// Mia's return wants).
type Away = (
    &'static str,
    &'static str,
    fn(&mut Room, usize),
    u64,
    bool,
    &'static [(u8, u8)],
    Option<u8>,
);

/// Mia's connection is lost.
fn lose(room: &mut Room, mia: usize) {
    room.silent.push(mia);
}

/// Mia leaves on purpose.
fn quit(room: &mut Room, mia: usize) {
    let now = room.now;
    room.guests[mia].1.leave(now, Refusal::Left);
}

/// The first seat's player drops or leaves: kept for them for
/// `RECONNECT_US` after the host times them out, else the host's own
/// player takes it (`Server::host_takes_first_seat`).
fn hero_away(probes: &mut Probes) {
    let cases: [Away; 4] = [
        (
            "lobby: the main character's player returns within 60 seconds",
            "a lost connection's player returns 30 seconds later with the seat's token and is welcomed into the first seat again; the host's player stays where it was",
            lose,
            30,
            true,
            &[],
            Some(0),
        ),
        (
            "lobby: the host takes the main character after 60 seconds",
            "a lost connection's player stays away past the 60 seconds the seat is kept, so the host's own player moves from seat 1 to the first seat",
            lose,
            61 + crate::link::TIMEOUT_US / 1_000_000,
            false,
            &[(1, 0)],
            None,
        ),
        (
            "lobby: the host takes the main character when its player leaves",
            "a player who leaves on purpose keeps no seat, so the host's own player moves into the first seat at once",
            quit,
            0,
            false,
            &[(1, 0)],
            None,
        ),
        (
            "lobby: a player back after the takeover is a late guest",
            "a player who returns with the token after the host took the first seat is welcomed into the seat the host left",
            lose,
            61 + crate::link::TIMEOUT_US / 1_000_000,
            true,
            &[(1, 0)],
            Some(1),
        ),
    ];
    for (name, wanted, away, after, back, moves, returns) in cases {
        let (mut room, mia, host) = mia_leads();
        away(&mut room, mia);
        room.pump(seconds(after) + 20);
        let back = back.then(|| {
            room.silent.retain(|index| *index != mia);
            let again = room.rejoin(mia);
            room.pump(40);
            room.seat(again)
        });
        let seen = (
            room.moves(),
            back.flatten(),
            room.server().occupied(Seat(0)),
        );
        probes.check(
            name,
            wanted,
            seen.0 == moves && seen.1 == returns && seen.2 && room.seat(host).is_some(),
            format!(
                "moves {:?}, the return's seat {:?}, the first seat taken {}",
                seen.0, seen.1, seen.2
            ),
        );
    }
}

/// Four-slot lobby: three remote guests join the host, guest 1 toggles
/// `creating` and submits a `LobbyCharacter`, blocking then unblocking `can_start`.
fn multi_pc_four_slots(probes: &mut Probes) {
    let mut room = Room {
        server: Some({
            let mut server = Server::lobby(config(4));
            server.in_process(HOST_PLAYER);
            server
        }),
        ..Room::new()
    };
    // Two guests share a name but not a lasting id. The third joins
    // through Steam: the host takes its Steam ID over the id it sends.
    let ids = [
        (Peer::Local(1), 21),
        (Peer::Local(2), 22),
        (Peer::Steam(77), 23),
    ];
    let [a, _b, c] = ids.map(|(at, player)| {
        room.join_from(
            at,
            Credentials {
                player,
                ..credentials("Mia", BUILD)
            },
        )
    });
    room.pump(20);
    let mut players: Vec<(usize, u64)> = (room.events.iter())
        .filter_map(|event| match event {
            ServerEvent::LobbyJoined { slot, player, .. } => Some((*slot, *player)),
            _ => None,
        })
        .collect();
    players.sort_unstable();
    let joined = players.len();
    let hashed = [
        (1, sim::PlayerId::of_install(21).0),
        (2, sim::PlayerId::of_install(22).0),
        (3, sim::PlayerId::of_steam(77).0),
    ];
    probes.check(
        "lobby: each guest's lasting id comes with its join",
        "two guests of the same name join with their own ids, each a hash of the secret its game sent; a guest through Steam is known by a hash of its Steam ID",
        players == hashed,
        format!("slots and ids {players:?}"),
    );

    let mut lobby = ::session::lobby::Lobby::new(
        "host".into(),
        "ja".into(),
        ::session::lobby::Collision::Limited,
    );
    lobby.set_multi_pc(true, true, Vec::new());
    for (name, player) in [("Mia", 21), ("Mia", 22), ("Rev", 77)] {
        let _ = lobby.join(name.into(), sim::PlayerId(player));
    }
    let host_char = LobbyCharacter {
        class: 0,
        female: false,
        portrait: "po_pmhc01".into(),
        abilities: [14, 14, 12, 12, 10, 10],
        skills: [2, 0, 0, 0, 0, 0, 0, 0],
        name: "Protag".into(),
        feats: Vec::new(),
        class_name: b"Soldier".to_vec(),
    };
    lobby.submit_character(0, host_char.clone());
    room.server().send_lobby(&lobby);
    room.pump(10);

    room.guests[a].1.creating(true);
    let before = room.events.len();
    room.pump(10);
    let creating_seen = room.events[before..]
        .iter()
        .any(|e| matches!(e, ServerEvent::LobbyCreating { slot: 1, on: true }));
    lobby.set_creating(1, true);
    let blocked_while_creating = !lobby.can_start();

    let guest_char = LobbyCharacter {
        name: "GuestHero".into(),
        ..host_char
    };
    room.guests[a].1.submit_character(guest_char.clone());
    let before = room.events.len();
    room.pump(10);
    let mut submitted_seen = false;
    for event in &room.events[before..] {
        if let ServerEvent::LobbySubmitCharacter { slot: 1, character } = event {
            submitted_seen = true;
            lobby.submit_character(1, (**character).clone());
        }
    }
    // The two other guests have not made theirs yet: Start waits for them.
    let waits_for_others = lobby.not_ready() == Some(::session::lobby::NotReady::NothingToPlay(2));
    for slot in [2, 3] {
        lobby.submit_character(slot, guest_char.clone());
    }
    let can_start_after = waits_for_others && lobby.can_start();
    room.server().send_lobby(&lobby);
    room.pump(10);

    let guest_saw = room.last_lobby(c).is_some_and(|(slot, got)| {
        slot == 3
            && got.is_new_game
            && got.slots[1].as_ref().is_some_and(|s| {
                s.playing == Playing::NewPc && !s.creating && s.character == Some(guest_char)
            })
    });
    probes.check(
        "lobby: four slots and parallel Co-PC character creation",
        "three remote guests join alongside host (4 slots); guest creation blocks Start, and so does a guest who has not made a character, until every character is submitted and broadcast",
        joined == 3 && creating_seen && blocked_while_creating && submitted_seen && can_start_after && guest_saw,
        format!(
            "joined {joined}, creating {creating_seen}, blocked {blocked_while_creating}, submitted {submitted_seen}, can_start {can_start_after}, broadcast {guest_saw}"
        ),
    );
}

/// The lasting ids of the guests the host's lobby said joined, by slot.
fn joined_ids(room: &Room) -> Vec<(usize, u64)> {
    let mut ids: Vec<(usize, u64)> = (room.events.iter())
        .filter_map(|event| match event {
            ServerEvent::LobbyJoined { slot, player, .. } => Some((*slot, *player)),
            _ => None,
        })
        .collect();
    ids.sort_unstable();
    ids
}

/// A player's id cannot be stolen. Player A's game sends its secret 21.
/// Every client reads only A's public id, a hash of 21. A thief who sends
/// that public id as its own secret, or a Steam player's Steam ID, joins
/// as someone else. A second game that sends A's secret while A plays is
/// refused (`Refusal::SamePlayer`), and once A has gone quiet a game with
/// A's secret is A again and takes over.
fn ids_cannot_be_stolen(probes: &mut Probes) {
    let mut room = Room {
        server: Some({
            let mut server = Server::lobby(config(4));
            server.in_process(HOST_PLAYER);
            server
        }),
        ..Room::new()
    };
    let with = |player: u64, name: &str| Credentials {
        player,
        ..credentials(name, BUILD)
    };
    room.join_from(Peer::Local(1), with(21, "A"));
    room.pump(20);
    let public = sim::PlayerId::of_install(21).0;
    room.join_from(Peer::Local(2), with(public, "thief"));
    room.join_from(Peer::Local(3), with(77, "steam thief"));
    room.pump(20);
    let ids = joined_ids(&room);
    let stolen = ids.iter().any(|&(slot, id)| slot != 1 && id == public)
        || ids
            .iter()
            .any(|&(_, id)| id == sim::PlayerId::of_steam(77).0);
    let secret_shown = ids.iter().any(|&(_, id)| id == 21);
    probes.check(
        "lobby: a player's id cannot be stolen",
        "the host gives each player a hash of what its game sends: the id other clients read cannot be sent back to join as its player, nor can a Steam ID over the network, and no client is told a secret",
        ids.first() == Some(&(1, public)) && ids.len() == 3 && !stolen && !secret_shown,
        format!("slots and ids {ids:?}"),
    );
    // A lobby of its own, so a seat is free for the game that takes over.
    let mut room = Room {
        server: Some({
            let mut server = Server::lobby(config(4));
            server.in_process(HOST_PLAYER);
            server
        }),
        ..Room::new()
    };
    let a = room.join_from(Peer::Local(1), with(21, "A"));
    room.pump(20);
    let before = room.events.len();
    let twin = room.join_from(Peer::Local(4), with(21, "A again"));
    room.pump(20);
    let refused = room.events[before..].iter().any(|event| {
        matches!(
            event,
            ServerEvent::Refused {
                refusal: Refusal::SamePlayer,
                ..
            }
        )
    });
    let twin_ended = room.names(twin).contains(&"ended");
    room.silent.push(a);
    room.pump((super::server::TAKEOVER_QUIET_US / STEP_US) as usize + 10);
    let before = room.events.len();
    room.join_from(Peer::Local(5), with(21, "A back"));
    room.pump(20);
    let back = room.events[before..]
        .iter()
        .any(|event| matches!(event, ServerEvent::LobbyJoined { player, .. } if *player == public));
    probes.check(
        "lobby: two games of one install",
        "a second game that sends a playing player's id is refused while that player is heard from, and takes over once the first has gone quiet",
        refused && twin_ended && back,
        format!("refused {refused}, the second game ended {twin_ended}, taken over {back}"),
    );
}

/// The host's own player is seated once the world is in, whoever joined the
/// lobby. A guest who sends another id is seated too. A second game of the
/// host's own install, which sends the host's id, is refused in the lobby.
fn the_host_keeps_its_player(probes: &mut Probes) {
    const OWN: u64 = 21;
    let with = |player: u64, name: &str| Credentials {
        player,
        ..credentials(name, BUILD)
    };
    let seats = [OWN + 1, OWN].map(|theirs| {
        let mut own = config(3);
        own.credentials.player = OWN;
        let mut server = Server::lobby(own);
        server.in_process(HOST_PLAYER);
        let mut room = Room {
            server: Some(server),
            ..Room::new()
        };
        let guest = room.join_from(Peer::Local(1), with(theirs, "guest"));
        room.pump(20);
        room.server().start();
        room.pump(10);
        room.begin();
        room.pump(20);
        let host = room.join_from(HOST_PLAYER, with(OWN, "host"));
        room.pump(50);
        (room.seat(guest), room.seat(host))
    });
    probes.check(
        "lobby: the host's own player is always seated",
        "a guest with another id sits in seat 1 and the host in seat 0; a guest with the host's id is refused and the host sits in seat 0",
        seats == [(Some(1), Some(0)), (None, Some(0))],
        format!("the guest's and the host's seats: {seats:?}"),
    );
}

/// A player who joins after Start, in the slot of one who left, takes a
/// free seat and never the one the lobby gave to another.
fn late_joiner_takes_a_free_seat(probes: &mut Probes) {
    let mut room = Room::new();
    let ada = room.join("Ada", BUILD);
    let kim = room.join("Kim", BUILD);
    room.pump(20);
    quit(&mut room, ada);
    room.pump(20);
    room.server().start();
    room.pump(10);
    let late = room.join("Late", BUILD);
    room.pump(20);
    room.begin_with(&[(0, Seat(0)), (2, Seat(1))]);
    room.pump(20);
    let host = room.host_joins();
    room.pump(20);
    let seats = [host, kim, late].map(|index| room.seat(index));
    probes.check(
        "lobby: a player who joins after Start takes a free seat",
        "the host sits in seat 0, Kim in seat 1 as the lobby planned, and the late player in seat 2",
        seats == [Some(0), Some(1), Some(2)],
        format!("seats {seats:?}, the late player saw {:?}", room.names(late)),
    );
}

/// A player whose game was closed and started again has lost the seat's
/// token, and is known by the lasting id. They get their own seat back,
/// though a seat before it is free: while the host still waits for the old
/// connection, and once it has given up on it.
fn restarted_game_gets_its_seat(probes: &mut Probes) {
    let with = |player: u64, name: &str| Credentials {
        player,
        ..credentials(name, BUILD)
    };
    let seats = [2, 30].map(|away| {
        let mut room = Room::new();
        let ada = room.join_from(Peer::Local(1), with(31, "Ada"));
        let kim = room.join_from(Peer::Local(2), with(32, "Kim"));
        room.pump(20);
        room.server().start();
        room.pump(10);
        room.begin();
        room.pump(20);
        room.host_joins();
        room.pump(20);
        quit(&mut room, ada);
        lose(&mut room, kim);
        room.pump(seconds(away));
        let again = room.join_from(Peer::Local(7), with(32, "Kim"));
        room.pump(50);
        (room.seat(kim), room.seat(again))
    });
    probes.check(
        "lobby: a game started again gets its player's seat back",
        "Kim sat in seat 2 and sits there again after 2 seconds away and after 30, though seat 1 is free",
        seats == [(Some(2), Some(2)); 2],
        format!("Kim's seats before and after, by the time away: {seats:?}"),
    );
}

/// The lobby's checks.
pub fn probes() -> Probes {
    let mut probes = Probes::default();
    the_host_keeps_its_player(&mut probes);
    late_joiner_takes_a_free_seat(&mut probes);
    restarted_game_gets_its_seat(&mut probes);
    round_trips(&mut probes);
    gathering(&mut probes);
    multi_pc_four_slots(&mut probes);
    ids_cannot_be_stolen(&mut probes);
    leaving(&mut probes);
    closing(&mut probes);
    arriving(&mut probes);
    without_lobby(&mut probes);
    hero_seats(&mut probes);
    hero_leaves_at_start(&mut probes);
    hero_away(&mut probes);
    hero_for_the_session(&mut probes);
    probes
}
