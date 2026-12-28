//! Tells the processes of a server where the others are.
//!
//! Each process runs one universe or several. The [`Directory`] is a small service that all of
//! them can reach over TCP. A process rents a universe for [`LEASE`] and renews that every
//! [`RENEWS_EVERY`] ([`Member`]). The answer has the addresses to which the players of the
//! other universes connect, and the tick that the server has come to. When a process stops,
//! its lease ends, and another process that asks for the same universe gets it.
//!
//! The directory only gives addresses and the time. `Database::claim` makes sure that only one
//! process writes a universe. So a process that cannot reach the directory goes on with what
//! it heard last. A directory that starts again learns everything from the processes. For the
//! first [`LEARNS`] it rents a universe only to a process that runs it already, because a
//! process that waits could ask before the one that has the universe.
//!
//! All processes and the directory have the same secret. Every message has a checksum that
//! needs the secret, so nobody else can send players to a wrong address. The messages are not
//! encrypted, because they contain no secrets.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use sim::TickRate;

/// How long a process has a universe after it asked for it.
pub const LEASE: Duration = Duration::from_secs(5);
/// How often a process renews its lease.
pub const RENEWS_EVERY: Duration = Duration::from_secs(1);
/// How long both sides wait for the other one.
const PATIENCE: Duration = Duration::from_secs(2);
/// After this time a directory that has just started knows who runs a universe. A process
/// notices after [`RENEWS_EVERY`] that it has to connect again, and then it can still wait for
/// the old connection.
pub const LEARNS: Duration = RENEWS_EVERY.saturating_add(PATIENCE);
/// The most connections at the same time. More are closed at once.
const MOST_CONNECTIONS: usize = 256;

const MAGIC: [u8; 4] = *b"KJKD";
const FORMAT: u8 = 2;
const NONCE_LEN: usize = 32;
const MAC_LEN: usize = 32;
/// An address: 4 or 6, the 16 bytes of the number, and the port.
const ADDRESS_LEN: usize = 19;
const ASK_LEN: usize = 8 + 8 + 2 + 8 + 1 + ADDRESS_LEN;
/// The longest answer: every universe that a server can have.
const MOST_ANSWER: usize = 10 + 1_024 * (2 + ADDRESS_LEN);

/// The secret that the processes of a server share.
#[derive(Clone)]
pub struct Secret([u8; 32]);

impl Secret {
    /// The words can have any length. Long random ones are best.
    pub fn of(words: &str) -> Self {
        Self(blake3::derive_key("kjk directory secret", words.as_bytes()))
    }

    fn mac(&self, side: &[u8], nonce: &[u8; NONCE_LEN], parts: &[&[u8]]) -> blake3::Hash {
        let mut hasher = blake3::Hasher::new_keyed(&self.0);
        hasher.update(side).update(nonce);
        for part in parts {
            hasher.update(part);
        }
        hasher.finalize()
    }
}

/// What a process asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ask {
    /// A number that each process chooses at random when it starts.
    pub process: u64,
    pub universe: u16,
    /// Where the players of the universe connect.
    pub address: SocketAddr,
    /// The last tick of the universe.
    pub tick: u64,
    /// The process had the universe already, and so it runs it.
    pub runs: bool,
}

/// What the directory answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The process has the universe.
    Rented {
        /// The tick that the server has come to.
        tick: u64,
        /// Where the players of each universe connect. A universe that nobody has rented is
        /// not here.
        servers: BTreeMap<u16, SocketAddr>,
    },
    /// Another process has the universe. Its players connect here.
    Taken { by: SocketAddr },
    /// The directory has just started and does not know yet whether another process has the
    /// universe.
    Unsure,
}

struct Lease {
    process: u64,
    address: SocketAddr,
    until: Instant,
}

/// What the service knows.
pub struct Directory {
    /// Until then it learns who runs the universes.
    learns_until: Instant,
    leases: BTreeMap<u16, Lease>,
    /// A tick, and when the server came to it.
    clock: Option<(u64, Instant)>,
}

impl Directory {
    /// A directory that starts at `now` and knows nothing.
    pub fn new(now: Instant) -> Self {
        Self {
            learns_until: now + LEARNS,
            leases: BTreeMap::new(),
            clock: None,
        }
    }

    /// The tick that the server has come to at `now`.
    fn tick(&self, now: Instant) -> Option<u64> {
        self.clock.map(|clock| tick_at(clock, now))
    }

    /// Answers `ask`, which came at `now`.
    pub fn answer(&mut self, now: Instant, ask: Ask) -> Answer {
        self.leases.retain(|_, lease| lease.until > now);
        match self.leases.get(&ask.universe) {
            Some(other) if other.process != ask.process => {
                return Answer::Taken { by: other.address };
            }
            None if !ask.runs && now < self.learns_until => return Answer::Unsure,
            _ => {}
        }
        let lease = Lease {
            process: ask.process,
            address: ask.address,
            until: now + LEASE,
        };
        self.leases.insert(ask.universe, lease);
        // The clock never goes back. After a new start of the directory, the universe that is
        // ahead of the others says how late it is.
        let tick = match self.tick(now) {
            Some(tick) if tick >= ask.tick => tick,
            _ => {
                self.clock = Some((ask.tick, now));
                ask.tick
            }
        };
        let servers = self.leases.iter();
        Answer::Rented {
            tick,
            servers: servers
                .map(|(universe, lease)| (*universe, lease.address))
                .collect(),
        }
    }
}

fn tick_at((tick, since): (u64, Instant), now: Instant) -> u64 {
    let passed = now.saturating_duration_since(since).as_micros() as u64;
    tick + passed * u64::from(TickRate::default().hz()) / 1_000_000
}

fn put_address(out: &mut Vec<u8>, address: SocketAddr) {
    let (kind, number) = match address.ip() {
        IpAddr::V4(ip) => (4, ip.to_ipv6_mapped()),
        IpAddr::V6(ip) => (6, ip),
    };
    out.push(kind);
    out.extend(number.octets());
    out.extend(address.port().to_le_bytes());
}

fn number<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (first, rest) = bytes.split_first_chunk::<N>()?;
    *bytes = rest;
    Some(*first)
}

fn take_address(bytes: &mut &[u8]) -> Option<SocketAddr> {
    let [kind] = number(bytes)?;
    let ip = std::net::Ipv6Addr::from(number::<16>(bytes)?);
    let ip = match kind {
        4 => IpAddr::V4(ip.to_ipv4_mapped()?),
        6 => IpAddr::V6(ip),
        _ => return None,
    };
    let address = SocketAddr::new(ip, u16::from_le_bytes(number(bytes)?));
    (address.port() != 0 && !ip.is_unspecified() && !ip.is_multicast()).then_some(address)
}

impl Ask {
    /// `nth` counts the questions of a connection.
    fn to_bytes(self, nth: u64) -> Vec<u8> {
        let mut out = nth.to_le_bytes().to_vec();
        out.extend(self.process.to_le_bytes());
        out.extend(self.universe.to_le_bytes());
        out.extend(self.tick.to_le_bytes());
        out.push(u8::from(self.runs));
        put_address(&mut out, self.address);
        out
    }

    fn from_bytes(mut bytes: &[u8]) -> Option<(u64, Self)> {
        let bytes = &mut bytes;
        let nth = u64::from_le_bytes(number(bytes)?);
        let ask = Self {
            process: u64::from_le_bytes(number(bytes)?),
            universe: u16::from_le_bytes(number(bytes)?),
            tick: u64::from_le_bytes(number(bytes)?),
            runs: match number(bytes)? {
                [0] => false,
                [1] => true,
                _ => return None,
            },
            address: take_address(bytes)?,
        };
        bytes.is_empty().then_some((nth, ask))
    }
}

impl Answer {
    fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        match self {
            Self::Taken { by } => {
                out.push(0);
                put_address(&mut out, *by);
            }
            Self::Rented { tick, servers } => {
                out.push(1);
                out.extend(tick.to_le_bytes());
                for (universe, address) in servers {
                    out.extend(universe.to_le_bytes());
                    put_address(&mut out, *address);
                }
            }
            Self::Unsure => out.push(2),
        }
        out
    }

    fn from_bytes(mut bytes: &[u8]) -> Option<Self> {
        let bytes = &mut bytes;
        match number(bytes)? {
            [0] => {
                let by = take_address(bytes)?;
                bytes.is_empty().then_some(Self::Taken { by })
            }
            [1] => {
                let tick = u64::from_le_bytes(number(bytes)?);
                let mut servers = BTreeMap::new();
                while !bytes.is_empty() {
                    let universe = u16::from_le_bytes(number(bytes)?);
                    servers.insert(universe, take_address(bytes)?);
                }
                Some(Self::Rented { tick, servers })
            }
            [2] => bytes.is_empty().then_some(Self::Unsure),
            _ => None,
        }
    }
}

fn set_patience(stream: &TcpStream, reads: Duration) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(reads))?;
    stream.set_write_timeout(Some(PATIENCE))
}

/// Fills `buffer` before `until`. The read timeout alone would begin again after each byte, so
/// somebody without the secret could keep a connection with a byte now and then.
fn read_until(
    stream: &mut TcpStream,
    mut buffer: &mut [u8],
    until: Instant,
) -> std::io::Result<()> {
    while !buffer.is_empty() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        stream.set_read_timeout(Some(left))?;
        match stream.read(buffer) {
            Ok(0) => return Err(std::io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => buffer = &mut buffer[count..],
            Err(why) if why.kind() == std::io::ErrorKind::Interrupted => {}
            Err(why) => return Err(why),
        }
    }
    Ok(())
}

fn broken(what: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, what)
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The directory as a service. It ends when this is dropped.
pub struct Service {
    address: SocketAddr,
    stops: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Service {
    /// Starts the service at `address`. Port 0 is any free one.
    pub fn start(address: SocketAddr, secret: Secret) -> std::io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        let address = listener.local_addr()?;
        let stops = Arc::new(AtomicBool::new(false));
        let is_over = Arc::clone(&stops);
        let thread = std::thread::Builder::new()
            .name("kjk-directory".into())
            .spawn(move || listen(&listener, &secret, &is_over))?;
        Ok(Self {
            address,
            stops,
            thread: Some(thread),
        })
    }

    pub const fn address(&self) -> SocketAddr {
        self.address
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.stops.store(true, Ordering::Relaxed);
        // The thread waits for a connection, so it gets one.
        let mut own = self.address;
        if own.ip().is_unspecified() {
            own.set_ip(match own {
                SocketAddr::V4(_) => std::net::Ipv4Addr::LOCALHOST.into(),
                SocketAddr::V6(_) => std::net::Ipv6Addr::LOCALHOST.into(),
            });
        }
        let is_awake = TcpStream::connect_timeout(&own, PATIENCE).is_ok();
        if let Some(thread) = self.thread.take().filter(|_| is_awake) {
            let _ = thread.join();
        }
    }
}

fn listen(listener: &TcpListener, secret: &Secret, stops: &Arc<AtomicBool>) {
    let directory = Arc::new(Mutex::new(Directory::new(Instant::now())));
    let mut guests: Vec<JoinHandle<()>> = Vec::new();
    for (nth, stream) in listener.incoming().enumerate() {
        if stops.load(Ordering::Relaxed) {
            break;
        }
        guests.retain(|guest| !guest.is_finished());
        let Ok(stream) = stream else {
            // For example too many open files. It can be better after a moment.
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        if guests.len() >= MOST_CONNECTIONS {
            continue;
        }
        let (directory, secret) = (Arc::clone(&directory), secret.clone());
        let stops = Arc::clone(stops);
        let guest = std::thread::Builder::new()
            .name("kjk-directory-guest".into())
            .spawn(move || {
                // A process that is gone, or somebody without the secret.
                let _ = serve(stream, nth as u64, &secret, &directory, &stops);
            });
        guests.extend(guest);
    }
}

/// Answers the questions of one process until it is gone.
fn serve(
    mut stream: TcpStream,
    nth: u64,
    secret: &Secret,
    directory: &Mutex<Directory>,
    stops: &AtomicBool,
) -> std::io::Result<()> {
    // A process asks once a second.
    set_patience(&stream, PATIENCE)?;
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    // Nobody can guess it without the secret, and no two connections have the same.
    let mut hasher = blake3::Hasher::new_keyed(&secret.0);
    hasher.update(b"nonce").update(&now.to_le_bytes());
    hasher.update(&nth.to_le_bytes());
    let nonce = *hasher.finalize().as_bytes();
    let mut hello = MAGIC.to_vec();
    hello.push(FORMAT);
    hello.extend(nonce);
    stream.write_all(&hello)?;
    for expected in 0.. {
        let mut ask = [0; ASK_LEN + MAC_LEN];
        read_until(&mut stream, &mut ask, Instant::now() + PATIENCE)?;
        let now = Instant::now();
        let (body, mac) = ask.split_at(ASK_LEN);
        // `blake3::Hash` compares in constant time.
        if secret.mac(b"ask", &nonce, &[body]) != *mac {
            return Err(broken("the other side has another secret"));
        }
        let ask = Ask::from_bytes(body).filter(|(nth, _)| *nth == expected);
        let (nth, ask) = ask.ok_or_else(|| broken("the question is damaged"))?;
        if stops.load(Ordering::Relaxed) {
            return Ok(());
        }
        let answer = lock(directory).answer(now, ask).to_bytes();
        let mac = secret.mac(b"answer", &nonce, &[&nth.to_le_bytes(), &answer]);
        let mut reply = (answer.len() as u32).to_le_bytes().to_vec();
        reply.extend(&answer);
        reply.extend(mac.as_bytes());
        stream.write_all(&reply)?;
    }
    Ok(())
}

/// The connection of a process to the directory.
struct Line {
    stream: TcpStream,
    nonce: [u8; NONCE_LEN],
    nth: u64,
}

impl Line {
    fn open(directory: SocketAddr) -> std::io::Result<Self> {
        let mut stream = TcpStream::connect_timeout(&directory, PATIENCE)?;
        set_patience(&stream, PATIENCE)?;
        let mut hello = [0; MAGIC.len() + 1 + NONCE_LEN];
        stream.read_exact(&mut hello)?;
        match hello.split_first_chunk::<5>() {
            Some(([magic @ .., FORMAT], nonce)) if *magic == MAGIC => Ok(Self {
                stream,
                nonce: nonce
                    .try_into()
                    .map_err(|_| broken("the greeting is damaged"))?,
                nth: 0,
            }),
            _ => Err(broken("this is no directory of this version")),
        }
    }

    fn ask(&mut self, secret: &Secret, ask: Ask) -> std::io::Result<Answer> {
        let nth = self.nth;
        self.nth += 1;
        let mut bytes = ask.to_bytes(nth);
        let mac = secret.mac(b"ask", &self.nonce, &[&bytes]);
        bytes.extend(mac.as_bytes());
        self.stream.write_all(&bytes)?;
        let mut len = [0; 4];
        self.stream.read_exact(&mut len)?;
        let len = u32::from_le_bytes(len) as usize;
        if len > MOST_ANSWER {
            return Err(broken("the answer is too long"));
        }
        let mut answer = vec![0; len + MAC_LEN];
        self.stream.read_exact(&mut answer)?;
        let (body, mac) = answer.split_at(len);
        if secret.mac(b"answer", &self.nonce, &[&nth.to_le_bytes(), body]) != *mac {
            return Err(broken("the directory has another secret"));
        }
        Answer::from_bytes(body).ok_or_else(|| broken("the answer is damaged"))
    }
}

/// What a process heard from the directory.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// Whether this process has the universe. None before the first answer.
    pub is_ours: Option<bool>,
    /// Where the players of each universe connect. An address stays here when its process has
    /// stopped, until another process has the universe. A ship that is sent there waits on
    /// the disk.
    pub servers: BTreeMap<u16, SocketAddr>,
    clock: Option<(u64, Instant)>,
    /// Why the directory could not be reached the last time.
    pub trouble: Option<String>,
}

impl Known {
    /// The tick that the server has come to by now.
    pub fn tick(&self) -> Option<u64> {
        self.clock.map(|clock| tick_at(clock, Instant::now()))
    }
}

/// Rents a universe for a process, and renews that on a thread of its own.
///
/// A process that waits to take a universe over also has one. It begins the universe when
/// `is_ours` becomes true, and has to claim it from the database then.
pub struct Member {
    known: Arc<Mutex<Known>>,
    tick: Arc<AtomicU64>,
    stops: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Member {
    /// `ask` has the last tick that the universe is known to have come to.
    pub fn start(directory: SocketAddr, secret: Secret, ask: Ask) -> std::io::Result<Self> {
        let known = Arc::new(Mutex::new(Known::default()));
        let tick = Arc::new(AtomicU64::new(ask.tick));
        let stops = Arc::new(AtomicBool::new(false));
        let shared = (Arc::clone(&known), Arc::clone(&tick), Arc::clone(&stops));
        let thread = std::thread::Builder::new()
            .name(format!("kjk-member-{}", ask.universe))
            .spawn(move || renew(directory, &secret, ask, &shared))?;
        Ok(Self {
            known,
            tick,
            stops,
            thread: Some(thread),
        })
    }

    /// What the directory said last.
    pub fn known(&self) -> Known {
        lock(&self.known).clone()
    }

    /// The universe has come to `tick`.
    pub fn note_tick(&self, tick: u64) {
        self.tick.store(tick, Ordering::Relaxed);
    }
}

impl Drop for Member {
    fn drop(&mut self) {
        self.stops.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

type Shared = (Arc<Mutex<Known>>, Arc<AtomicU64>, Arc<AtomicBool>);

fn renew(directory: SocketAddr, secret: &Secret, ask: Ask, (known, tick, stops): &Shared) {
    let mut line: Option<Line> = None;
    let mut runs = ask.runs;
    while !stops.load(Ordering::Relaxed) {
        let begun = Instant::now();
        let ask = Ask {
            tick: tick.load(Ordering::Relaxed),
            runs,
            ..ask
        };
        let opened = match line.take() {
            Some(line) => Ok(line),
            None => Line::open(directory),
        };
        let asked = Instant::now();
        let answered = opened.and_then(|mut line| Ok((line.ask(secret, ask)?, line)));
        {
            let mut known = lock(known);
            known.trouble = None;
            match answered {
                Ok((answer, open)) => {
                    line = Some(open);
                    match answer {
                        Answer::Rented { tick, servers } => {
                            runs = true;
                            known.is_ours = Some(true);
                            known.servers.extend(servers);
                            // The answer was made in the middle of the way and back.
                            let made = asked + asked.elapsed() / 2;
                            known.clock = Some((tick, made));
                        }
                        Answer::Taken { by } => {
                            known.is_ours = Some(false);
                            known.servers.insert(ask.universe, by);
                        }
                        // The next answer says more.
                        Answer::Unsure => {}
                    }
                }
                Err(why) => known.trouble = Some(why.to_string()),
            }
        }
        std::thread::park_timeout(RENEWS_EVERY.saturating_sub(begun.elapsed()));
    }
}

#[cfg(feature = "probes")]
pub mod probes {
    use super::*;

    fn address(port: u16) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], port))
    }

    fn ask(process: u64, universe: u16, tick: u64) -> Ask {
        Ask {
            process,
            universe,
            address: address(4_000 + process as u16),
            tick,
            runs: false,
        }
    }

    /// A process that runs its universe already.
    fn running(process: u64, universe: u16, tick: u64) -> Ask {
        Ask {
            runs: true,
            ..ask(process, universe, tick)
        }
    }

    /// Only one process has a universe, and another one gets it when the lease has ended.
    pub fn a_universe_has_one_process() {
        let begun = Instant::now();
        let mut directory = Directory::new(begun);
        let start = begun + LEARNS;
        let after = |ms: u64| start + Duration::from_millis(ms);
        let rented = |tick, servers: &[(u16, u16)]| Answer::Rented {
            tick,
            servers: (servers.iter())
                .map(|(universe, port)| (*universe, address(*port)))
                .collect(),
        };
        assert_eq!(
            directory.answer(start, ask(1, 0, 1_000)),
            rented(1_000, &[(0, 4_001)])
        );
        let taken = Answer::Taken { by: address(4_001) };
        assert_eq!(directory.answer(after(4_000), ask(2, 0, 0)), taken);
        // The clock goes on, and a universe that is behind does not put it back.
        assert_eq!(
            directory.answer(after(4_000), ask(3, 7, 10)),
            rented(1_500, &[(0, 4_001), (7, 4_003)])
        );
        // The first process renews its lease, and then it stops.
        directory.answer(after(4_500), ask(1, 0, 1_560));
        assert_eq!(directory.answer(after(9_400), ask(2, 0, 0)), taken);
        assert_eq!(
            directory.answer(after(9_501), ask(2, 0, 0)),
            rented(2_187, &[(0, 4_002)])
        );
        // A new directory learns the time from the universe that is ahead.
        let mut new = Directory::new(after(9_900));
        new.answer(after(10_000), running(3, 7, 2_200));
        // A process that waits asks first. It does not get the universe of the one that runs
        // it.
        assert_eq!(new.answer(after(10_000), ask(1, 0, 0)), Answer::Unsure);
        let Answer::Rented { tick, .. } = new.answer(after(10_000), running(2, 0, 2_250)) else {
            panic!("nobody else has the universe");
        };
        assert_eq!(tick, 2_250);
        let taken = Answer::Taken { by: address(4_002) };
        assert_eq!(new.answer(after(10_100), ask(1, 0, 0)), taken);
        // A universe that nobody runs is free after a while.
        assert_eq!(new.answer(after(12_800), ask(4, 1, 0)), Answer::Unsure);
        let free = new.answer(after(12_901), ask(4, 1, 0));
        assert!(matches!(free, Answer::Rented { .. }));
    }

    /// Every message is the same after it was read, and damaged ones are refused.
    pub fn the_messages_are_read_again() {
        let six = SocketAddr::from(([0x2001, 0xdb8, 0, 0, 0, 0, 0, 5], 4_242));
        let asked = Ask {
            address: six,
            ..running(9, 3, u64::MAX)
        };
        let bytes = asked.to_bytes(5);
        assert_eq!(bytes.len(), ASK_LEN);
        assert_eq!(Ask::from_bytes(&bytes), Some((5, asked)));
        let all = (0..1_024).map(|universe| (universe, six)).collect();
        let answers = [
            Answer::Unsure,
            Answer::Taken { by: address(1) },
            Answer::Rented {
                tick: 77,
                servers: all,
            },
        ];
        for answer in answers {
            let bytes = answer.to_bytes();
            assert!(bytes.len() <= MOST_ANSWER);
            assert_eq!(Answer::from_bytes(&bytes), Some(answer));
            assert_eq!(Answer::from_bytes(&bytes[..bytes.len() - 1]), None);
        }
        let nowhere = Answer::Taken { by: address(0) };
        assert_eq!(Answer::from_bytes(&nowhere.to_bytes()), None);
    }

    /// Waits until `is_so` for a member, but not longer than 20 seconds.
    fn wait_for(what: &str, member: &Member, is_so: impl Fn(&Known) -> bool) {
        let begun = Instant::now();
        while !is_so(&member.known()) {
            let known = member.known();
            assert!(begun.elapsed() < LEASE * 4, "{what}: {known:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Processes find each other over TCP. One of them stops, and the one that waits for its
    /// universe gets it. Nobody without the secret gets an answer or keeps a connection. The
    /// directory can stop and start again.
    pub fn processes_find_each_other() {
        let secret = Secret::of("a long secret of this probe");
        let service = Service::start(address(0), secret.clone()).expect("a free port");
        let at = service.address();
        let start = |secret: &Secret, ask| {
            Member::start(at, secret.clone(), ask).expect("a thread for the member")
        };
        let first = start(&secret, ask(1, 0, 5_000));
        wait_for("the first process", &first, |known| {
            known.is_ours == Some(true)
        });
        let second = start(&secret, ask(2, 1, 0));
        wait_for("the second process", &second, |known| {
            known.servers.get(&0) == Some(&address(4_001))
        });
        assert!(second.known().tick() >= Some(5_000));
        let stranger = start(&Secret::of("another secret"), ask(3, 2, 0));
        wait_for("the stranger", &stranger, |known| known.trouble.is_some());
        assert_eq!(stranger.known().is_ours, None);
        assert!(stranger.known().servers.is_empty());
        drop(stranger);

        // Somebody who sends one byte now and then does not keep the connection.
        let mut slow = TcpStream::connect(at).expect("the directory listens");
        let begun = Instant::now();
        while slow.write_all(&[0]).is_ok() {
            assert!(begun.elapsed() < PATIENCE * 3, "the directory waits on");
            std::thread::sleep(PATIENCE / 10);
        }

        let waits = start(&secret, ask(4, 0, 0));
        wait_for("the process that waits", &waits, |known| {
            known.is_ours == Some(false)
        });
        drop(first);
        wait_for("the lease of the first process ends", &waits, |known| {
            known.is_ours == Some(true)
        });
        wait_for("the second process hears of it", &second, |known| {
            known.servers.get(&0) == Some(&address(4_004))
        });

        drop(service);
        wait_for("the directory is gone", &second, |known| {
            known.trouble.is_some()
        });
        let known = second.known();
        assert_eq!(known.is_ours, Some(true));
        assert_eq!(known.servers.len(), 2);
        let _service = Service::start(at, secret).expect("the port is free again");
        wait_for("the directory is back", &second, |known| {
            known.trouble.is_none()
        });
    }
}
