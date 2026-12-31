# The network (`net`, `kjk net`, `kjk host`, `kjk join`)

The host's
world is the only truth; clients receive it exactly and run ahead only for
their own seat. All sans-IO: state machines fed bytes and a `NetTime`.
Co-op on top of it (seats and bodies, holds, save copies): `COOP.md`.

## Layers (`crates/net`)
- `wire`, `link`: the 23-byte header, frames, acks, RTT and loss, one
  reliable ordered channel (sliced, paced), keepalive, timeout.
- `handshake`: hello, cookie, connect with the build and each game's world
  data (`vfs::fingerprint` groups that build worlds); a typed `Refusal`.
  A host may have a join password (`JoinKey`): the client proves it with a
  keyed BLAKE3 over the host's cookie (the password never travels), the
  host compares in constant time and refuses "wrong password". Wrong
  passwords are answered at most 4 a second per sending host (an IPv4
  address or IPv6 /64, whatever its ports) and 32 a second from everyone
  (past that, dropped), so online guessing goes at 32 a second at most;
  a captured proof can still be attacked offline, and a reconnect token
  travels in clear (see below). Hellos are limited per host too (32 a
  second). The version of the protocol is 26 (`wire::PROTOCOL_VERSION`). The
  comment on that constant says what each version added. A host refuses a
  player whose kjk has another version. `kjk-server` often has no files of a
  game, so it compares its mods instead. The entry `server-mods`
  (`wire::SERVER_MODS`) in the list of the games has one digest for all mods
  and their order. The host's entry also names the mods, and the refusal
  repeats these names. Other hosts ignore the entry.
- `codec`: snapshots as exact XOR deltas against one the peer confirmed,
  LZ4-compressed when that is smaller (`pack`: a fight's deltas by half,
  keyframes by ~10); an 8-byte hash check on every rebuild. The modules
  left go as a 32-byte digest and max entity ID (`BLOB_DIGEST`) in a keyframe
  and as one byte (`BLOB_SAME`) in a delta (they change only at an install,
  which starts an epoch). Synced mod components (`Parts::mod_components`)
  travel as one delta-compressed blob after `tail_cold`; `authority_only`
  components never leave the host.
  Crafts, shots and the end of the tail are sent only when one of the three
  changed, so a snapshot without a change has 13 bytes.
- `session`: `Server` (seats, input buffer, slack, snapshots, installs),
  `Client` (rebuild, clocks, commands, prediction, view).
- `io`: `Udp` (`[::]` takes IPv4 too; a receive buffer of 2 MiB, or of 8 MiB
  for a host with more than 8 seats), `Loopback`,
  `SimNet`; `netem`: seeded conditions, `KJK_NETEM` or `--netem`.

## Rates and rules
- 125 Hz ticks; snapshots every 2nd tick, or every 4th with more than 4 seats
  (every tick in-process, every 32nd to a host's own client). The host judges
  the link of each player every 2 s. When more than 10% of the packets were
  lost, or the RTT is more than twice its lowest value, the player gets fewer
  snapshots. The next interval in the list 1, 2, 3, 4, 6 and 8 ticks then
  counts. After 5 s without trouble the interval goes back by one step. When
  nothing in the world has changed for 64 ticks, a snapshot goes only every
  8th tick. A host splits and hashes a tick's
  snapshot only when a frame, a hold or a joiner reads it.
- Each command carries its view lag (its tick minus the remote
  time shown, the lead in it: about the RTT and 75–80 ms more, 181 ms at
  100 ms RTT and 375 at 300; the sim rewinds at most the time in the rule
  `sabers.lag.rewind_ms`, and delays blade hits on that seat for the
  defender's block up to `sabers.lag.grace_ms`). A missing one: the seat's last
  for 16 ticks, then its idle command (`Command::idle`, `COOP.md`).
- A command that comes after the step of its tick began is late. The host can
  still be stepping this tick on a thread beside the network. What the player
  pressed in a late command is pressed in the next command of the seat, and the
  late command is repeated until one comes in time. So a press counts once, also
  when the key stays down over several late commands. Packets can change their
  order, so the host compares a late command with the commands before and after
  its tick, and not with the newest one. Two presses of the same key in one
  late packet count as one.
- A press does not count when the player made it more than 250 ms ago (`PRESS_US`)
  and its command comes that late too. So a connection that was held up does not
  carry out old presses. The host finds the age of a packet from the newest packet
  of its own that the player had then (`Link::age_us`). The clock of the player's
  game does not matter for this. On a slow PC it can be seconds behind the host, and
  what the player presses there still counts. While commands come late, the last one
  is repeated for up to 32 ticks and not 16, because a slow PC sends them only once
  in a long frame.
- When the clock of the player's game stands still, a frame makes no command. A key
  that was down only in such frames is pressed in the next command. It is forgotten
  after 250 ms when the host says nothing meanwhile.
- Client lead: slack + loss margin; remote view D = interval + p95 jitter
  + 4 ms behind arriving snapshots. The host measures each command's slack
  when its tick is stepped (a late one's too, negative); the loss margin
  grows only for misses of commands the client made, not for ticks it
  skipped after a long frame. `kjk net margins` compares sessions with
  different margins (host and player stepping in frames, hitches). Prediction restores the newest
  snapshot and steps again (beside the frames, see `kjk join` below);
  own-avatar mismatches are logged by cause.
- A tick that the client's clock jumped over has no command. The client then
  predicts it with the last command, as the host does.
- The loss margin of a player who steers a vehicle grows to 6 frames
  (`Margins::driver_loss_frames`), and that of everybody else to 3. The
  prediction of a driver may run 62 ticks past the newest snapshot
  (`DRIVER_HORIZON`), and that of everybody else 50 (`HORIZON`). A vehicle is
  fast, so one late command moves it by metres. `docs/VEHICLES.md` has the
  measurements.
- Protocol 26 added the axes of a pilot to a command (`Command::vehicle_axes`,
  bit 11 of the mask). It also added the actions for seats, ships and
  journeys, such as `Action::EnterSeat`, `Action::OrderHelm` and
  `Action::OrderTravel`, and the messages 33, 34 and 35 (section "Several
  active cells").
- Baselines: a client confirms the newest snapshot it rebuilt with every
  commands frame, a frame held at the horizon too (it makes no new
  command, so it sends the commands not acked yet). After 16 frames in a
  row against a baseline it no longer holds, it asks for a keyframe. The
  newest baseline that a frame named stays in the client's ring, also when
  newer snapshots fill the ring, because the host uses it until it hears
  of a newer confirmed one (`ClientRing`). A
  frame against a baseline newer than every snapshot it holds is not
  counted: that is a keyframe of at most 16 KiB, still on its way over the
  reliable channel. After a larger one the host sends no difference before
  the client has it.
- Large snapshots (`session::parts`, protocol 24): a keyframe of more than
  16 KiB, and a difference that needs more than 16 fragments, go in parts of
  16 KiB over the reliable channel. At most one round trip of data and one
  part are on their way at a time. A notice, a screen or a save's end is sent
  between two parts, so it does not wait for the whole snapshot. The host
  sends a player no difference until the player has the large snapshot, so
  two of them are never on their way to one player. The player's clock
  reports go by themselves meanwhile, one for each snapshot interval. A
  snapshot may have up to 32 MiB (2,048 parts). A player who needs a larger
  one is removed, and is told its size and the limit. The host's own player
  gets a large snapshot in one message of at most 4 MiB.
- The link keeps a record of its last 1,024 packets. A packet still in
  flight when its slot is taken is declared lost then, and the walks over
  the records (resend, loss, the oldest in flight) skip a slot that holds
  another packet. Before, a peer that went quiet for more than 256 of our
  packets (a hitch, a burst of lost acks) left the walk reading newer
  packets' records as older ones: the reliable channel stopped resending
  and never delivered again.
- The send rate of the reliable channel (`link::Rate`) starts at 256 KiB/s
  and never goes above that. The link counts what arrives in windows of at
  least 200 ms, one round trip and 32 packets. Two rules lower the rate to
  90% of what arrived in a second. The first applies after two windows in a
  row in which 25% more packets were lost than the path loses at any rate.
  It stops at 16 KiB/s. The second applies when the smoothed round trip is
  75 ms longer than it was. It stops at 64 KiB/s, and applies again only
  once the round trip has grown by 75 ms more. After either rule the rate
  stays for 1 s. What is lost in that second counts as the path's own loss.
  When that loss explains why the rate was lowered, the old rate comes back.
  A window without trouble raises the rate by 3%. The link of the host's own
  player has no rate.
- Messages that wait for the link: a client keeps up to 512 messages while
  the window of its reliable channel is full. An action that finds no room
  is dropped and counted (`ClientStats::actions_dropped`). `Loaded` and
  `Resync` always find room, because the host waits for the first and the
  player's picture for the second. The host keeps up to 64 messages for
  each player. It removes a player only when messages wait and the player
  has confirmed nothing for 4 s (`CONTROL_STALL_US`). While messages wait
  for a player, new sounds and explosions are not sent to it. At most 320
  actions of one player wait for a tick (`MAX_WAITING_ACTIONS`). One
  `Resume` of that player always has room, because during a break the others
  wait until it comes.
- Keyframes a player asks for: the host sends at most one every 2 s
  (`KEYFRAME_EVERY_US`). From the request until that keyframe, a
  confirmation of an older snapshot does not make it a baseline again. A
  `Loaded` that names a snapshot the host no longer has is accepted when
  the player has confirmed a newer one of the same epoch. Otherwise it is
  answered with a keyframe.
- The own character (`play_view`): a prediction that changes what its legs
  or torso play at a tick already shown (the host's hit, parry or bounce,
  which the client never predicts) is a rewrite (`play.own_rewrites` in a
  dump; at 150 ms RTT in a duel, ~170 ticks in runs of 8–15). The
  own figure plays on the sim's skeleton's timing (`cast::Figure::adopt`),
  so the animation the host started shows as far in as the host has it
  (QUIRKS.md Q-0072); its place is corrected
  as before (50 ms half-life, a snap past 64 units).
- Installs: clients plan in parallel, commit locally, `check_after`, and
  go on from the state after the party entered the module, as the host
  does. The world resumes when all loaded or after 30 s (a late loader
  catches up). With more than 4 seats it resumes as soon as 80% of the
  players have loaded. `kjk host --headless --quorum PERCENT` changes this
  number. A guest cannot compute the result when the host loads a save
  in place. It cannot either when it was sent a keyframe and the world keeps
  modules it left before, because a keyframe has only the digest of those.
  `Installed` tells such a guest that the result's keyframe follows, and the
  host sends it at once, while the guest builds the level. The guest starts
  from that keyframe, so it plays at the resume. When the world waits only
  for such downloads, it waits at most 6 s more (`KEYFRAME_WAIT_US`). Then
  it goes on, and the guest plays when its keyframe has arrived. Each
  `Installer` keeps built areas (`session::AreaCache`). A
  player still building the level it joined in when an install starts
  hands that level over first, then the install's (`provide_level`). A
  world made from a snapshot alone, as a guest's is, takes back what the
  snapshot tells of the scripts' state (`State::take_told`), so it
  installs as the host's world does.
- Ending: a disconnect goes in three packets (`HostQuit`, `Left`). A
  player whose session ends (the host quit or removed it, refused the
  world built here) goes back to the main menu, which says why
  (`net_join::leave_ended`, `kjk --notice` across the restart); scripted
  and headless runs go on to their script's end.
- Coming back: a player whose link times out joins again by itself with
  its seat's token (`ClientConfig::rejoin_us`; `kjk join` tries 45 s,
  from the same socket), told so on screen. The host keeps a timed-out
  player's seat 60 s for the token, and the token stays the seat's across
  rejoins (an attempt whose accept was lost leaves the next the same
  one). A token naming a connection still open (a new port, before the
  host's own timeout) takes its seat over only once the host has heard
  nothing from it for 1 s (`TAKEOVER_QUIET_US`); before that it is
  refused `InUse` and the rejoining client tries again. Tokens travel in
  clear: one who sees a token can take that seat when its player goes
  quiet, never while it plays. A rejoin that lands in another seat (the
  host restarted) ends the session. A link that broke the protocol frees
  its seat at once.
- The host's own player joins its host in the same process
  (`Server::in_process`). Its attempt never gives up, and the first seat
  is kept for it until it is in. Before, a host whose first frame took over
  5 s (`handshake::GIVE_UP_US`) lost its own player, and the first guest
  took seat 0 and drove the host's character.
- A join the host never answers ends after `handshake::GIVE_UP_US`, and
  the player is told what came back (issue 340). When nothing came back,
  the message asks the player to check the address, that the host has
  finished loading, and that the host's firewall lets kjk receive UDP on
  the port. Windows usually counts a VPN such as Radmin VPN or Hamachi as
  a public network, so the host must allow kjk on public networks too.
  When the host's machine said that nothing takes the port (Windows reports
  that on the next receive), the message says no game is hosting there.
  When the host answered but did not let the player in, the message says
  so (`Client::heard_host`). The host logs each address that asks to join
  (`ServerEvent::Asked`, once per address among the last 64), so a host's
  log shows whether a player's packets reach it at all. A Windows host
  whose IPv4 socket beside the IPv6 one is refused (another program holds
  the port for IPv4) does not start, since no IPv4 player could join it.
- A player who joined sees the loading screen ("Waiting for the host")
  until the host's first keyframe is rebuilt (`ClientEvent::Playing`).
  Before, the world was drawn meanwhile from the stage's own start, which
  never stepped. That showed a black screen, or characters in their bind
  pose (a Discord report over Radmin VPN). Over a slow link a big module's
  keyframe takes seconds: the Unknown World's temple from a save, at
  1 Mbit/s and 80 ms round trip, took 2.6 s.
- A player's game keeps its seat's token for each host it joined, in
  `seats.json` in the kjk folder (`game::seat_tokens`), and joins with it
  the next time. So a game that crashed and was started again gets back
  the seat the host kept for it, and the companion that seat drove.
  Before, it joined as a new player. It took another seat and watched the
  party while its old companion stayed kept, and a second crash left the
  host saying all its seats were taken (issue 306). When the host still
  hears the token's seat (`InUse`: another game on the same machine plays
  it), the game joins again without the token. Scripted and headless runs
  keep no tokens.
- A server can send a player to another server with `Server::send_away`. The
  player's connection ends with `Refusal::Moved`, which has the address of the
  other server. The client joins that one with the token of its seat and tells
  the game with `ClientEvent::Moved`. A player who did not hear the answer
  gets it again after joining the old server once more. The old server
  remembers this for 60 seconds. When the player left with a ship, it
  remembers it for as long as it runs, for the last 1,024 of these players.
  A client that is sent on more than 4 times in a row gives up. The game
  keeps the token for the new server too, so a game that was started again
  joins either of the two servers and gets its character back.
- Actions name objects by their index in the module: those waiting are
  dropped when an install starts and when it commits, and none is taken
  while it loads or from a player not loaded in the current epoch.
- A player's client holds the actions its game makes before the host has
  heard that it loaded the world they name, and sends them right after its
  `Loaded` (`Client::act`). A guest's game makes such actions after its
  client committed an install, while the client holds its `Loaded` back
  until the new area can be drawn. The host's own player's game makes them
  in its first frames, before its client has joined. Before, the host
  dropped them, and a game that sent a request once never got it. A guest's
  "Join nearby conversations" option and its open screen were lost after
  every area change that way. So was any action the host's own game made
  in the first frame of a session, such as the saved stance set pick. An
  action made while an install comes in names
  the world being left, and is still dropped.

## Processes (`launcher`, `game`)
- Solo (`kjk play`, `kjk sim view`): the server and its own client over
  `Loopback` in lockstep: scripted runs record and show what they did
  before the network. The views draw the host's own snapshots (shared,
  never copied); the client predicts nothing (the host steps each tick in
  the same frame) and rebuilds every 32nd tick's snapshot, hash-checked, so
  the codec stays proven in every session (`net.json`'s `rebuilt`,
  `check_failures`) without costing a rebuild a tick. The step thread has
  each checked tick split, hashed and packed on a thread of its own
  (`Stepped::beside`). The client rebuilds it on another thread
  (`ClientConfig::rebuild_beside`) and lands it at the next frame. So the
  check costs the frame almost nothing. It used to cost that frame about
  2 ms on an M4 Max. After an install the client gets the host's level
  only once it has heard of the install (`Solo::level_owed`). An install
  that starts while a menu or the lost box holds the world goes out as a
  whole snapshot, which can reach the client after the host committed. The
  level given before that was dropped, the client never loaded, and the
  world stood still for the 30 s load wait (issue 643).
- `kjk host`: the same for `--seats`, listening on UDP 29170; a net thread
  (`net_thread`) pumps the socket and links, so acks never wait for a
  frame. Every stepped hash goes to `hashes.txt`. A tick stepped beside
  the frame (`game::sim_worker`) is split there too, as the server keeps
  it for its players' frames when one can be made of it (its parts and
  check: `Stepped::new_hashed`), and hashed, so the frame neither splits
  nor hashes it (issue 229). A host's frame hands only its last tick to
  the step thread (docs/SIM.md, "The step thread"). A tick a slow frame
  steps itself is split when a frame first reads it. It says "listening on"
  once its stage is loaded: `cargo xtask duo` and `refusals` join on that
  line (whole lines only, a line still being written is not read).
- `kjk join <host>`: handshake, then the host's stage loads while the net
  thread answers; its own avatar and camera predicted, every other player
  and creature from the host's snapshots at the remote view. A guest's
  frame steps no world (issue 229), as a host's does not
  (`game::sim_worker`):
  - **Its new ticks** go to a thread with the live world as the frame
    makes their commands, and land at the next frame's start: what it
    shows of its own seat is a frame behind, as a host's is, blended by
    the predicted clock of the frame that made them against the newest
    tick shown, so it trails the clock by a tick and a frame, evenly.
  - **A rewind** (`session::rebase`: the world restored from the newest
    host snapshot and stepped again to the tick made) runs on a thread of
    its own while frames go on, one at a time, and lands at a frame's
    start: its world replaces the live one, and the next steps bring it to
    the tick made. What it changes is shown with them, its correction
    too, so the view never meets a world behind the one it drew. A rewind
    made for a world since replaced (a hold, a resume, an install) is
    dropped by its generation.
  - **When**: at once when this seat's body as predicted differs from the
    host's at a snapshot's tick (or a body was taken or lost), else at
    most every `REBASE_EVERY_US` (32 ms). Each snapshot is compared as it
    comes, as before; what the host changed that the body has not met
    yet reaches the predicted world that much later at most.
  - **Snapshots**: a rewind makes whole snapshots only from the oldest
    own tick the view still reads (`Client::set_view_from`); before it,
    this seat's body and the bolts in flight, which the next snapshot is
    compared with. The host's snapshots and the predictions are handed to
    the view shared, never copied.
  - The session's lock is held for none of it: the net thread stamps
    datagrams as they arrive, so the round trip and the lead are not
    lengthened by frames. Before, each snapshot rewound on the frame,
    under the lock, and the lead grows with the longest recent frame, so
    a costly rewind fed itself: the Taris Undercity (`tar_m04aa`) at
    80 ms RTT ran a guest at 9–15 fps. Measured there (2026-11-09, host
    and guest on one machine, 1080p): solo 254 fps, the guest 198 at
    80 ms RTT and 198 at 150, the host 177; solo with a second game
    running beside it, as each side of a co-op pair has here, about 200.
  - A thread that dies (a panic in a step) is not waited on: its rewinds
    run in the caller from then on, and a live world lost with its steps
    is made again from the newest snapshot. The probes run both in the
    caller, a rewind landing a frame later as on a thread, so a seed
    still plays the same session byte for byte; `kjk net probes`
    ("rewinds") checks the rewind and the steps against stepping the
    world directly, threads that die included, and `kjk net session`
    plays sessions with rewinds on their thread (a clean link, `wan`'s, a
    hold, the threads killed mid-session, a KOTOR module) and from every
    snapshot as before. Every session checks that what a client shows of
    its own seat never goes back in time while its clocks run.
- **A flood of datagrams**: a host reads its socket until nothing is there
  and then plays its next tick. After `io::MAX_READS_IN_A_ROW` datagrams
  `recv` answers once that nothing is there, also when more are waiting. So a
  sender who never stops cannot keep the host from its tick. The datagrams
  that are too long count too, also while the host reads Steam or the relay
  beside the socket. What does not fit into the buffer of the socket is
  lost, as on a bad line. This is the group "flood" of `kjk net probes`,
  and the part with the relay is in the group "relay".
- **Through Steam** (`io::steam`, the `steam` feature, on by default):
  beside UDP, a host takes players through Steam's relayed messages
  (`ISteamNetworkingMessages`), so nobody forwards a port. The session's
  `Socket` carries both at once: a datagram leaves by its peer's kind
  (`Peer::Addr` or `Peer::Steam`), the handshake and link above are the
  same. Steam opens as app 480 (Valve's "Spacewar" test app, until kjk has
  an app of its own), so friends see the host "playing Spacewar". The
  menu's host always offers it (`kjk host --steam` when scripted) and sets
  the rich presence Steam's friends list reads: a friend's "Join Game" (or
  an invite) joins from their main menu, and the Join screen and `kjk join`
  take `steam:<id>` or a hosting friend's name. Without Steam running (or
  with `KJK_STEAM=0`) it is by address alone. Headless and scripted runs
  never open Steam unless they host with `--steam` or join a `steam:` host.
  The build copies Steam's library (`libsteam_api`) beside `kjk`
  (`crates/launcher/build.rs`); `--no-default-features --features probes` builds
  without it, and so does the release (`cargo xtask dist`, docs/RELEASE.md),
  which ships no Valve code.
- **By join code (`io::relay`, the `relay` feature, on by default and included in release packages)**:
  beside UDP and Steam, a host opens a short room code (`XXX-XXX`, e.g.
  `K7P-4MX`) backed by the $0 Cloudflare STUN-only signaling Worker in
  `services/relay-signal/` (`https://relay.kjkengine.com`, running on
  Cloudflare Workers Free Plan). The Worker only swaps STUN/LAN UDP candidates
  and ephemeral X25519 public keys. The host keeps a WebSocket open to its
  room, and the room sends each guest over it the moment the guest is ready
  (`services/relay-signal/README.md` explains the steps and the free plan's
  limits). Zero gameplay traffic touches the Worker, and no TURN relay is
  used. Both peers discover their public UDP endpoint through two STUN
  servers, `stun.cloudflare.com:3478` and `stun.l.google.com:19302` (no port
  forwarding required). The host asks again every 20 seconds, which keeps its
  NAT mapping open, and publishes a changed address. A guest waits 20 seconds
  for the host to answer. Both perform directional challenge-nonce UDP hole-punching (`KJKP`),
  with challenged address migration if a NAT mapping rebinds mid-session. Every
  `Peer::Relay` datagram (`KJKE`) is encrypted (`X25519` + full-transcript
  `BLAKE3` KDF + `ChaCha20-Poly1305` with a 64-packet anti-replay window).
  Because public keys are exchanged via the signaling Worker without
  out-of-band verification, encryption protects against network eavesdroppers
  rather than a compromised signaling Worker, and joining reveals the host's
  public/LAN IP candidates to anyone with the code. Override the signaling URL
  with `KJK_RELAY_URL` / `--relay-url`, or disable automatic menu-lobby join
  codes with `KJK_RELAY=0`.
- Refused players are told why: another build, "Your KOTOR files do not match
  the host's. The override folder differs.", "the host's 3 seats are all taken". The data
  compared is each game's world groups alone
  (`vfs::fingerprint::world_fingerprint`: ~850 files and 4 GB for all
  three games, not the 34,000 files and 9 GB of the voices, sounds and
  movies too), hashed once and cached as it goes, the loading screen
  counting it in tenths. `dialog.tlk` is not compared. Aspyr's Mac table
  differs from the Windows one in an options screen's text, which no
  level reads, and in 46 blank lines, which read the same in both tables
  (`docs/SCRIPTS.md`). The lines a level's
  scripts read are in its digest, so a guest whose table differs there
  (another language, a community patch) is refused once its level is
  built, told its scripts or `dialog.tlk` differ (issue 261).
- Each run writes `net.json` (with the net feel's 250 ms samples);
  `KJK_PERF=1` adds `net.*` spans and counters to `trace.json`. Measured
  (`end_m01aa`'s fight, 100 ms RTT): ~60 KB/s down (97 before packing),
  4 KB/s up, RTT read 100–103. Of the unpacked delta, the module's
  creatures are ~70%: their Force state (`regen_at` moves every tick
  while a pool is full), player state and place, last command and timers
  (`kjk net bandwidth`).

## Several active cells (`session::cells_msg`)
A cell is one of the places that a universe simulates at once, such as a
module, a ship's inside or a sector of space. This is the format for a session
in which a player sees up to 4 cells (protocol 25). The server uses it when its
universe has several active cells, and the next two sections say how the host and
the client work. The space stage and `kjk-server` have such sessions. A session
with one module has the same bytes as before.

- Frames: the host sends `CELLS` (type 6) in place of `SNAPSHOT`, and the client
  sends `CELL_COMMANDS` (type 7) in place of `COMMANDS`. The messages 26 to 32
  prepare a cell, activate it, confirm that it is loaded, bring its keyframe in
  parts, end it, ask for an action in it, and say in which cell a notice is. The
  layouts are in the module's comment. Message 26 goes before the first message
  27 of every stay, also for the module in which the client already plays when
  the session goes over to this form. It is the only message that says what the
  place of the cell is, so a client that left the cell can load it again.
- An epoch counts the cells that one player was told to activate. It names one
  stay of a cell in the player's set. A cell that comes back has a new epoch.
- Portals: when a portal of an active cell comes, goes or changes, the host sends
  message 27 again with the epoch that the cell has already. The client replaces
  the portals and does nothing else (`CellActivate::only_portals`). The portals
  and the open portals go in the order of their numbers. The door of a ship
  moves with the ship, and every portal of a cell moves when the cell's origin
  moves. The host leaves that movement out (`Portal::at_rest`), because each
  datagram has the frames of its cells. The client adds it again
  (`Portal::placed`). So a flying ship needs no new message.
- Datagrams (`datagrams`): each one starts with the tick, the campaign's time,
  the open portals and the crossings, so it can be used without the others. The
  cell of the player's body goes first. A cell's change that does not fit in one
  datagram is cut into at most 16 fragments. A longer one goes in parts. A
  datagram has at most 1,120 bytes, also with 4 cells, 8 portals and a full list
  of crossings.
- Rows (`cells_rows`): in each send the cell of the body has 3,600 bytes for
  changed rows, or 900 in a session with more than 4 seats. Every other cell has
  300. All other cells together have 2,000 bytes for entities that the player
  does not know yet, the nearest first. In a fight with 12 creatures at 250 ms, a
  limit of 900 bytes made 70% of the characters next to the player old, by 80
  ticks on average, and the client predicted its character wrongly twice as often
  as in the classic form. With 3,600 bytes it predicts as well as there. On a slow
  link the limit falls to 900 bytes and rises again over 1,800
  (`cells_rows::OwnLimit`). A link is slow when packets wait on their way or when
  more than 20% of them are lost in 8 seconds. In the same fight 3,600 bytes need a link of 2
  Mbit/s for each player. A changed row that does not fit waits. A row that waited for 4 sends, or whose
  state in the client's confirmed snapshot is 1 second old, goes before nearer
  ones. A row whose state there is 2 seconds old always goes. When the list of
  mod component sections differs from the confirmed snapshot's list, every row
  goes, because a row names its sections by their places in that list.
- Rows that wait: the snapshot has such a row as it is in the client's confirmed
  snapshot. This can be an older state than the client drew last, because the
  confirmed snapshot is several sends old. The host therefore lists the rows
  that wait behind the seats' commands (`Payload::read_behind`). A listed row
  takes 1 byte, or 2 when 128 or more rows are between it and the one before. The
  client keeps the newest state that it has seen of each entity and draws that
  one (`CellRebuilt::newest`), so nothing that is drawn goes back. This was
  measured with 100 walking creatures in another cell than the player's, and a
  confirmed snapshot that is 1 to 8 sends old. The oldest state that is drawn is
  0.45 s old when nothing is lost, and 1.35 s old when 10% of the sends are lost.
- States (`codec::CellState`): the check of a cell's snapshot is made of one hash
  for each row, and it covers the cell's frame. A row that did not change is the
  same memory in the next state. The host does not hash it again, and the client
  does not decode it again. `codec::RowCache` encodes a changed row once for all
  players who have the same earlier row. A cell can have at most 200 creatures
  and 8 portals (`cells_rows::fits`). Each side remembers the last 64 snapshots
  of a cell (`codec::CELL_RING`).
- Hidden entities: a view leaves out the row of an entity that the player may not
  know of, and every place in the rest of the snapshot that names it
  (`Snapshot::redacted`). The rows of other entities and the values that a mod
  stores can still name it. The names of the templates of all objects that were
  made in play are sent too (`Snapshot::spawned`), without saying which of them
  is hidden.
- Ships that a player only sees (`session::drawn`): the exact ships of a large fight would
  need more than 1 MB/s for each player. In open space a player therefore gets only some
  ships as they are. These are the player's own ship, the ships that are docked to it or on
  a tow line with it, the target of its crew, the missiles that follow it or that it fired, and up to 8 ships that
  could touch it within half a second (`CellInterest::drawn` names all the others). Of the
  others the player gets a rounded place with 13 bytes. It has the position in steps of
  1/64 m, the rotation, and how far the engines are open. Within 8 km a ship gets a place in
  every 3rd send, and farther away in every 12th. The first 3 places go one send after the other,
  because the client can have an old body from a keyframe. The shields, the hull and the other
  components of such a ship go when they changed, at most twice in a second. In the view of
  the player the ship keeps the body that the confirmed snapshot has, so the check still
  covers everything that the client has. The places go behind the rows that wait
  (`Payload::read_all`), and the check does not cover them. The client works out from them
  where each ship is in every snapshot (`Tracks`, `CellRebuilt::shown`). A ship flies on for at
  most 1.5 seconds when no new place comes, because a ship that is far away gets one only in
  every 12th send. In this time it goes on to change its speed as it did between its last two
  places, for twice as long as these were apart. So a ship that speeds up stays close to its real
  place even when one place is lost. The client also starts its prediction from these
  places. The host decides every hit with the real ones.
- Shots of these ships (`session::far_shots`): a new shot in the state of a cell goes with each
  send until the client confirms one of them, which is about 8 times. The shots of 300 ships
  would need more than 100 KB/s in this way. The player's state therefore leaves out the shots
  of a ship that the player only sees. Such a shot goes behind the places of the ships, with
  about 20 bytes. It goes in the first send after it was fired, and a second time at least 4
  sends later, in case that the first one was lost. The place from which it was fired is rounded
  to 1/64 m and its speed to 1/16 m/s. When one of these shots has ended, the client is told
  which of them are still there. The client adds the shots to those of the state
  (`CellRebuilt::shown`).
- Room for these ships: they and their shots get at most 1,400 bytes in a send, and 300 bytes on
  a slow link. The shots get at most half of that.
  They get what everything else leaves of 2,200 bytes in a send. Under a highest rate they
  get what everything else leaves of that rate, so they lose detail before anything else
  does. When the room is short, the ships that have waited longest go first. After about one
  second a ship goes even without room.
- Other shots of ships: a snapshot has the shots in the order in which they were fired. The host
  says how many of the confirmed shots in a row are still there and how many are gone, and
  then sends the new ones (`codec`).
- Crossings (`crossings`): the datagrams of two cells can be lost one without the
  other. The host lists each entity that went from one cell to another until the
  client confirms it. The client draws the entity in the first cell until it has
  a snapshot from after the crossing of both cells. A row that waits counts as
  the older state that it shows. A datagram lists at most 256 bytes of crossings,
  and none from after its own tick. The host remembers at most 1,024 for each
  player.
- The keyframe of a cell in which the body is not (`Large::send_beside`): each
  part waits for twice the time that the part before it needs at the link's rate.
  It also waits until less than a quarter of a round trip of data is on its way.
  At 1 Mbps a keyframe of 300 KiB so needs 3.5 to 3.9 s. A notice then arrives
  within 0.6 s, and the body's cell waits at most 133 ms for a snapshot.
- Actions: an action for a cell names the cell and its epoch in message 31. The
  host drops and counts one for an unknown cell, an old epoch or a cell that the
  client has not loaded (`CellAction::admit`). An action such as `Bash` names an
  object by its number, and the number of a visitor that left is used again. So the
  message also says which entity had the number when the player acted, and the host
  drops the action when another one has it now. In every session the host refuses
  an action in message 7 that names a cell. An action for the whole universe, such
  as a pause, still goes in message 7.
- Visitors (`codec::visitors`): a creature that a module placed can walk into a
  cell with another level. The client has the level of that cell, which lacks the
  creature's name, appearance and other facts. The host therefore sends these
  facts beside the rows (`Snapshot::visitors`). They are sent only when they are
  not those of the client's confirmed snapshot. A cell without visitors has no
  byte more. The host sends only the visitors whose rows the player gets. A cell
  can have at most 256 visitors with 1 MiB of facts. The host logs a cell with
  more and does not send it. `Instances::in_snapshot` finds the facts, so all code
  that reads a snapshot has them.
- Notices: the messages 11, 12, 15, 24, 33, 34 and 35 (a screen, a sound, an explosion, a
  mod's notices, the contacts of the player's craft, the place in the galaxy and the crafts at
  ports) do not name a cell. In
  this form each goes inside message 32, which names the cell and its epoch. A client that does not have the cell with
  that epoch drops the message (`CellNotice::admit`).
- Place: message 34 tells a player where the own cell is in the galaxy
  (`session::places`). It has the star system and the place in it, or a place between the
  stars, or neither. It also has how the axes of the cell are turned, and the time of the
  galaxy. A client cannot work this out, because no snapshot has it. The host looks every 25
  ticks. It tells the place again after a step of more than 1,000 km, in another star system,
  after a turn, and after a minute. The message goes inside message 32 too. For the room
  inside of a ship, the host tells the place of the cell in which the ship flies. The game
  turns the sky itself while the ship turns.
- Crafts at ports: message 35 tells a player which crafts are at the ports of the own area
  (`session::ports`). It is only for ports of a station that lead into an area of the game, and
  only for crafts without an inside, such as an escape pod or a boarding pod. The snapshot of
  the area has neither the craft nor its seats, so the key for seats could not find them. The
  message has a list. For each craft it has the number of the craft, its first free seat, its
  record and the record of the port. The client knows from the record of the port where the
  craft is in the area. A player in the rooms of the station gets the same list with only the
  numbers, because nobody gets into these crafts from the rooms. The players in the cell with
  the craft get a third form when a player sits in it. It has the portal through the port of
  the craft, which leads into the area or into the rooms of another ship. The places at its
  first side are measured from the middle of the craft along its axes, so it does not change
  while the craft flies. The game of the player in the seat draws the doorway from it
  (`sim::CraftAtPort::looks_out`). The host looks every 25 ticks
  and sends the list only when it changed. The message goes inside message 32 too. After a load
  the host forgets which places and lists it told, and tells both again.

  | Who | Bytes of the list for each craft | How often |
  |---|---|---|
  | A player in an area with a craft at one of its ports | 18 to 22, and 19 with a usual number | Once when the player comes or the craft docks, and again when the first free seat changes or the craft leaves |
  | A player in the rooms of the station | 2 to 6, and 3 with a usual number | Once when the player comes or the craft docks, and again when it leaves |
  | A player in the cell with a craft at a port, while a player sits in the craft | About 192 | Once when the craft docks and the cell behind the port runs, and again when it leaves or everybody has got out |
  | Every other player | 0 | Never |

  One byte for the length of the list and the head of message 32 come on top of this for each
  message. While nothing changes the message needs 0 bytes for each player and tick. When the
  first free seat changes at every look, which is the most that can happen, one craft needs
  less than 1 byte for each player and tick. A game without such ports sends nothing.
- Hold: message 14 stops the world. In a session with one module it has the whole
  last snapshot. In this form it has only the tick (`msg::cells_hold`), and
  each reader refuses the other form. The host first sends the last state of every
  cell that the client has in message 29. It is filtered for that client. It is a
  difference when the client has a snapshot to make it against, and a keyframe
  otherwise. The hold goes behind the last part of the last cell, on the same
  ordered stream. The client therefore has the last state of all its cells when
  it reads the hold. A cell that the client has not loaded yet gets no last state.
  An action that a break lets through makes one more tick, and a new hold after
  it. A last state that is on its way then goes to its end, and the difference to
  the newer one goes after it. A player with a slow link therefore gets new states
  while others act in a break, and the hold after the last of them.

## A host with several active cells (`session::server`, crate `universe_host`)
The crate `universe_host` has no window and no renderer. `UniverseHost::turn` is
the loop of a host. It steps the universe on a worker thread, passes each tick to
the server (`Server::stepped_universe`) and tells it which cells each player
needs (`Server::set_interest`).

- How many cells: a universe runs at most 257 cells at once (`sim::MAX_ACTIVE_CELLS`), or
  fewer when its host says so. The game of a player who hosts has 4 cells for each seat and 1
  more, and at least 16 (`sim::cells_for`). A server whose settings name no other number has as
  many. This is enough when all players are at different places, because no player is sent more
  than 4 cells and the first area always runs. The space around a ship is one of the cells, and
  the room of a ship is one while a player is aboard. The first area of the space stage always
  runs. The host tells the game before each tick how many places the universe itself uses
  (`Cells::active_budget`), and an area is loaded into one of the others
  (`StreamPolicyConfig::for_host`).
- Which cells: `sim::interest` finds them. A player is sent the cell of the
  character, the cell of the craft that carries the player, the inside of this
  craft, the cells that the host adds as windows, and the cells behind open
  portals that are at most 30 m from the character. There are at most 4, in this
  order. After them comes the cell around a ship whose inside is behind such a
  portal. The player sees that cell through the windows of the ship, and needs it as
  soon as the character goes in. A craft carries whoever sits in one of its seats and
  whoever is in its inside. Only the cell for which the character waits goes before the windows,
  because the character cannot go on without it. The character waits for a cell
  when it stands in the doorway to it, or has walked on behind that doorway. The
  host reads the cells every 8 ticks, after every crossing, and at once when the
  list of players changes.
- Which cells run: a cell runs while a player is sent it, and while the character
  of a seat is in it. The character of a player who lost the connection counts
  too. The game can let fewer cells run at once than the players need (`Cells`).
  When a character then waits for a cell, the game can store another cell that is
  only near a player (`Used::is_only_near`). When every cell that runs has to
  stay, the host tells the game once who waits for which cell
  (`HostEvent::NoRoom`).
- Actions: the server puts the cell that a client named around each action
  (`Action::InCell`), and the action goes to that cell. `Action::EnterSeat` is the
  exception. It goes to the cell that the character is in, because sitting down in
  a ship from its inside takes the character into the ship's cell first.
- Stages: a cell that the host does not run yet is `Preparing`. When it runs, the
  host sends its activation and its keyframe, and the cell is `Sending`. When the
  client reports it with the right check (`CELL_LOADED`), it is `Live`. A cell
  whose reason has ended leaves the set 5 seconds later. When a new cell needs its
  place, it leaves at once.
- Portals wait for the client: a portal lets a character through only when the
  cell behind it is live for the character's player. The server orders this with
  `Action::CellReady`, so it is in every recording. A client that never reports a
  cell keeps its character on its side of the portal. The character is hurt there
  as usual. In a game that was just loaded no portal waits, until a host turns
  this on (`Universe::set_portals_wait`).
- A fight at a portal: fighters reach each other only in the same cell. Whoever
  is near an enemy at an open portal, or attacks near anybody there, is taken into
  one of its two cells and is kept there until the fight is over
  (`sim::universe_band`). An enemy behind a wall or a closed door does not count.
  The gates of a snapshot leave out a portal at which an
  enemy keeps the character. The client knows the attacks of its own character,
  and `sim::interest::goes_through` tells it where the character goes. A character
  that was kept, or whose client loaded the cell late, can have left the doorway's
  box on the far side. It goes over when nothing keeps it any more and it is still
  near the box. Behind the box and to each side of it this is twice the half depth
  of the band in which fighters are kept (`Portal::passed`), so 8 m when that is
  4 m.
- Bolts: a bolt goes through a portal when it flies towards the other cell. It
  stays while somebody who stays in the doorway is in front of it.
- The port of a station leads into an area that is somewhere else in the universe. The
  portal has the way between its two cells itself (`sim::Joint::Opening`), and everything
  above works in the same way there. Only the space of 8 m behind the box does not count
  at the end in the area, because the area goes on behind the opening.
- What an area behind a port adds: a player within 30 m of an open port is sent the people
  in the area, as with the doorway between two ships. A player in the area is sent the docked ship
  and the space around it in the same way. Each send then has up to 300 bytes for
  the people whose rows changed, 1 byte for each one that waits, and less than 100 bytes for
  the rest of the cell. The table is for 64 players in front of one doorway who are each sent
  the world 62 times in a second. It was measured with the session "64 players see a full
  area through a doorway" (`universe_host::probes::crowds`).

  | Doorway | Bytes for each player in a second | Bytes until the player has the area |
  |---|---|---|
  | Shut | 9,743 | 0 |
  | Open, with 60 creatures behind it | 35,930 | 4,242 in 0.21 s |
  | Open, with 200 creatures behind it, which is the most a cell can have | 45,223 | 8,256 in 0.21 s |

  The host sends 23 Mbit/s to all 64 players together in the last case. The oldest state of a
  creature that a player had was 102 ticks old.
- Which form: a session starts in the classic form. A session in open space changes to
  the cell form after its first step. In every other session, after the first step with two
  active cells the host tells every loaded player that its module is now a cell.
  The host sends a player the classic form until the first `CELL_COMMANDS` of
  that player arrives, and it takes both kinds of commands until then. A player
  who joins later starts in the cell form with a keyframe. An install of another
  module ends the cell form.
- Encoding: one job makes a send for all players whose characters are in the same
  cell (`cells_job`). Players who have the same snapshot and are sent the same
  rows get the same bytes. A changed row is encoded once for all players in the
  job who have the same earlier row.
- Keyframes: a player gets a keyframe of one cell at most every 2 seconds. When
  the snapshot that a player confirmed is older than the last 64 snapshots of the
  cell, the host sends a new keyframe.
- What a client has to know of keyframes:
  - A confirmation without a tick says that the client has no snapshot of the
    cell. The host believes it only when the next keyframe could start, which is
    2 seconds after the client got the last part of the one before. Until then
    the client may still be rebuilding that one. A client that lost its
    snapshots waits for the same time.
  - The host does not read `CELL_LOADED` for a cell while it still sends parts of
    that cell's keyframe or of a large difference, and it does not answer. The
    client therefore sends the message again after each reliable snapshot of the
    cell (`CELL_PART`).
  - `CELL_LOADED` names the tick of a snapshot that the client has. When that is
    not among the last 64 snapshots of the cell, or its check is wrong, the host
    sends a new keyframe. A client that loads a level slowly names the newest
    snapshot that it has, and not the first one.
- Idle cells: a cell in which nothing has changed for 64 ticks goes in one of 8
  sends. This is counted for each cell. The cell with the player's own character
  goes at least every 8 ticks. A client makes commands only for 50 ticks past the
  newest snapshot of that cell, or for 62 ticks when the player steers a vehicle.
  On a slow connection there are 8 ticks between two sends. One of 8 sends would
  be too rare then, and the client would stop making commands. In the classic form
  it is counted for the one cell that those players see, and it changes nothing for
  a player in the cell form. When the gates of a player change, that player's next
  4 sends go without this wait, because the gates are in the same datagram.
- Too large cells: a cell with more than 200 creatures that can fight is sent to
  nobody (`ServerEvent::CellRefused`). The creatures are counted once, when the cell
  begins to run.
- Many portals: the players are told at most 8 portals of a cell. A cell can have more of
  them when many ships with rooms have landed in one area. The host then tells the 8 that
  are closest to a player's character (`universe_host::view`). A character can also go
  through one of the others. The client does not predict that crossing, so it corrects
  the character once.
- Hidden entities: `AddedInterest::hidden` lists for each player the entities that
  the player may not know of. `Server::set_hidden` is told before a player joins,
  so the first keyframe does not name them either. The list works in both forms
  and also in a session with one cell. It is empty in KOTOR and TSL. The sounds
  and the explosions of hidden entities are not sent. A screen that a script opens
  for a player, and the notices of a mod, are sent as they are.
- What the sensors do not know: with `AddedInterest::by_sensors` the table hides the ships
  that no sensors of a player's side have found, with their shots and missiles. It also names the
  ships whose goods nobody has scanned (`SeatInterest::sealed`), and these ships are sent without a
  word about goods. `CellInterest::by_sensors` marks the cells in space. In their snapshots the
  dice of the host and the next free number are always the same (`sim::Unknown`), and a crossing of a
  hidden ship that is still listed names nobody. `Server::set_by_sensors` is told before a player
  joins. Until the first table comes, that player is sent no ship but the own one. This is on for a
  server (the setting `hide_unknown_ships`, `docs/SERVER.md`) and for a co-op host with other
  players. It is off for a player who is alone.
- Commands: with more than 4 seats a player gets only the own command back.
- Highest rate: `Server::set_highest_rate` limits the bytes per second for one
  player. The lowest limit is 10,000. The bytes of the UDP and IP headers are not
  counted. A server has the setting `player_kb_s` for it (`docs/SERVER.md`).
- What a client can do: every cell and every epoch that a client names is looked
  up in its own set of at most 4 cells. The host drops and counts an action for
  another cell. A client can make at most 320 actions wait at the server, and at
  most 320 more at the host's loop while a conversation or a menu stops the world.
  When the player leaves in that time, all of them are dropped except one that
  ends the break. The next player in the seat did not ask for them.
- New modules, when the universe brings the players there itself
  (`Universe::set_moves_players`): the host asks the game for the cell of the
  module (`Cells::modules_wanted`). The players who go stand still until that cell
  runs and until their clients have loaded it, or until the time of the rule
  `space.cells.area_wait_ms` has passed. Then they change into it. The session rule `new_module` says who goes.
  When the game cannot load the module, the host drops the request and tells the
  players (`HostEvent::NoModule`). A campaign with several areas does this
  (`docs/STAR-SYSTEMS.md`, "Flights in a campaign"), and so does `kjk-server`
  (`docs/SERVER.md`, "The areas of KOTOR").
- New modules in any other universe: a script that starts a new module moves
  everybody. A universe whose rule moves only some players is told that this is not
  possible while another player is elsewhere (`HostEvent::Refused`), and everybody
  plays on. The host then takes the request out of the universe before the next
  tick, and the recording has that (`RecordedCellLifecycle::RefuseModule`). So the
  players are not moved later, and the script has to ask again. The conversations,
  the trades and the pazaak matches of the cell end once, in the tick of the
  request.

- The player who hosts a campaign with several areas: the game of this player joins the host in the same
  program over the network, as the others do. Before that, `Server::reserve_for_host` keeps a seat
  for this player. It is the first seat, or the seat that the co-op lobby gave to the host when
  another player has the first one. The first seat plays the main character. When its player leaves
  for good, `Server::host_goes_first` sends the host's game away and lets it join again on the
  first seat. A game that hosts for others through a relay reaches its own host directly.

- Seats that are kept for good: in a project with `guests = "character"` the host tells the
  server which seats have a character (`Server::keep_for_good`). When the player of such a seat
  leaves, only the same token gets the seat back, however long it takes. The server never
  stores a token. It has a hash of it (`SeatKey`), and the save has the same hashes
  (`Server::keys_for_good`). A player whom the server moved to another server gives up the seat.
  A server without a host does this for every seat with a character. When all of its seats are
  taken or kept, `Server::open_longest_kept` opens the seat of the player who has been away the
  longest, but only after more than 60 seconds. The next new player gets the seat with its character
  (`HostEvent::SeatOpened`). When a ship with players arrives from another server and too few seats
  are open, the host opens as many as these players need in the same way.
- Words for a player: what became of an action is a `Notice`. A host that runs inside of the game
  puts it into words and sends the text (`Message::Notice`). `kjk-server` has no texts of the games,
  so it sends the notice itself (`Server::tell_notice`, message 36), and the player's game finds the
  words.

`kjk net probes` plays whole sessions with this loop over links that lose, delay
and reorder packets (`universe_host::probes`). `--only TEXT` plays only those with
the text in their name. `kjk net host-time` measures the
step, the search for the cells and the encoding. `kjk net cells` plays the two
long experiments:

- `--only bad_link --minutes 10`: four players with a round trip of 250 ms, 30 ms
  of jitter and 8% lost packets fight in a module and on board a ship that flies.
  Their corrections are sorted by what caused them, and compared with those of the
  same fights in the classic form. A client cannot avoid a correction after a blow,
  so the probe allows as many large ones as the classic form has, and a quarter
  more.
- `--only hostile_cells --seed 1..200`: an honest and a hostile player are in a
  session with three cells. The hostile one sends 13 kinds of lies
  (`universe_host::probes::liar`). The probe looks at the times of the host's
  ticks, at what the host keeps in memory, at the hashes of the world, at the
  entities that the hostile player may not know of, and at the corrections of the
  honest player. It compares them with sessions in which nobody lies.

## A client with several active cells (`session::client::cells`)
`Client` plays in both forms. The caller gets the same `Frame` in both. Only its
field `cell` says which cell it shows.

- Records: the client has a record for each cell of its set, at most 4. A record
  has the cell's level, its scene and its stay with the snapshots. Message 26
  makes a record and the event `ClientEvent::NeedCell`. The caller loads the level
  on its own thread and gives it to the client with `Client::provide_cell`. A
  caller that draws also calls `Client::scene_ready`. `ClientEvent::CellLeft` says
  that the cell is not needed any more. A fifth cell ends the session.
- Loaded: the client sends `CELL_LOADED` when it has the level, a snapshot and, if
  the caller draws, the scene. The first gate opens after that. When the level
  differs from the host's or cannot be loaded, the session ends if a character
  waits for the cell or is in it.
- Keyframes: the parts of a keyframe are put together as they arrive. The bytes
  are rebuilt on a thread of their own. Changes that arrive before the keyframe
  wait. At most 8 snapshots and 32 MiB of one cell wait.
- A lost base: the client confirms the cell without a tick until a new keyframe
  arrives. The cell form has no `Resync`.
- From the classic form: message 27 with the start byte 1 turns the snapshots that
  the client has into snapshots of the cell. The client plays on without a
  keyframe. A client that joins later gets no message `Level` and waits for the
  keyframe of the cell with its character.
- One picture (`client::pictures`, `crossings`): each cell has its own two
  snapshots between which the client draws, both in the frame of the shown cell at
  their own tick. An entity that crossed is drawn in one cell only. It goes in a
  straight line from its last known place to the next one. When news of a crossing
  comes late, the difference is taken away over 100 ms.
- Prediction (`client::doorways`, `sim::universe_near`): the client moves its own
  character ahead through a portal with the host's rule
  (`sim::interest::goes_through`). It makes the world of the cell behind the
  portal in the tick of the crossing, on the thread that corrects. A correction
  restores the players, everything that touches the own character, and the 6
  nearest others within 12 m. The rest of the cell does not move in the predicted
  world. `kjk net pilot SPACE INTERIOR` measures it with recordings of two modules,
  once for corrections in one cell and once for those that go through a portal. The
  port of a station that leads into an area is predicted too. The client uses the way of
  the portal and the host's rule for the room behind it (`sim::interest::way_with_room`).
- Not predicted: a portal of the new cell that the host has not named yet, a
  character that a power throws or that is on a link, and the rule that takes a
  fighter at a portal into the cell of its enemy.
- What a host can do: a player can join the game of a stranger, so the client does
  not trust the host. Every tick, epoch, cell and length is checked. A tick that
  is more than 60 seconds ahead is malformed, also in a hold or a resume. The bytes
  of a snapshot are freed when its cell leaves the set, and no thread rebuilds it
  then. When a thread panics over a snapshot, the client asks for a keyframe.
  `cells_probes::liar` plays a host that lies, to a client that does everything in
  its frame and to one that uses threads as the game does.
- Known limit: the client can predict a crossing that the host then takes back,
  because a creature stopped the character in the doorway. This lasted 24 to 280
  ms. An action that the player sends in this time names the new cell. The host
  drops it, and the player is not told.
- When the origin of the shown cell moves, a frame says so (`Kept::moved`,
  `Kept::drop_earlier`). The game then moves everything that it keeps in the same
  way (`OwnView::moved`). These are the snapshots that the view blends between, the
  shots of ships and their flashes, and the origin of the picture. Nothing on the
  screen changes its place. Only cells of open space have an origin that moves.
- Memory: each cell has 64 snapshots, and the classic form has 128. After the
  switch the client lets the snapshots of the classic form go. With 75 creatures
  in each cell it needs 73 MB in the classic form, 78 MB with two cells and 143 MB
  with four. `kjk net client-time` measures the work of a frame.

## The cells in a joined game (`game::net_cells`)
The game of a joined player loads the cells that the client names, spawns their
scenes hidden, and shows the scene of the cell with the player's character. A
session in the classic form does not run this code.

- Loading (`game::cell_loader`): each module is loaded on the workers of the
  `StreamLoader`. A cell for which a character waits is loaded first. The main
  thread only takes what is ready.
- Which scenes: the hardware tier allows 1 to 3 scenes with entities
  (`HardwareBudget::max_resident_render_cells`). The scene of a cell that has no
  room is loaded, and is spawned at the crossing behind the loading screen.
- A crossing puts the other scene in. It starts the views over, as a module change
  does, unless the player saw the cell through the doorway (the next section).
  The scene that was left stays, hidden, with the creatures, clothes and
  weapons that the views put into it (`game::left_scenes`). A player who turns
  round sees it again without a loading screen. When there is no room for it, it is
  taken down, and its cell is loaded once more. A cell for which a character waits
  takes the place of a hidden scene that nobody waits for.
- When video memory is short (`game::video_memory`): no hidden scene is spawned, and
  the hidden scenes are taken down before the shown scene loses any detail. A
  hidden scene that has only some of its entities goes too, after 32 frames without
  room. The next try comes after 2 seconds, and only when the bytes of the scene
  fit. The pause doubles each time, up to 64 seconds, and starts over when the
  player was in the cell. Until then the player comes into the cell behind the
  loading screen.
- What is drawn: the cell with the player's own character, and the part of another cell
  that the player sees through a doorway. `game::doorways::SeenDoorways` lists the
  doorways of each frame. The renderer puts the hidden scene of the other cell where the
  doorway leads and draws it in the same picture (`game_render::doorway_view`). It
  leaves out each point that the camera does not see through the opening. The other cell
  has its own lights, light probes, ambient light and fog. The two cells can be turned
  against each other by any angle.
- The camera and the character can be on different sides of a doorway. The renderer then
  draws what the camera sees through the opening from the other side. The picture stays
  the same when the shown cell changes.
- A door is in the opening while the other cell cannot be drawn. That is so while its
  scene is loading, while its pipelines are being compiled, on a hardware tier with one
  scene, and while video memory is short. The two halves of the door slide aside when the
  cell is ready. They also open 10 seconds after the scene came, and surfaces whose
  pipelines are missing then appear later. A player who comes through a doorway finds it
  open behind them. `game::doorways::DrawnOpen` names the doorways whose door was open in
  the last picture.
- The sky behind a doorway (`game::space_view`, `SpaceSky::behind`): two docked ships are at the
  same place in space, so both have the sky of the shown cell. The area at the port of a station
  has a sky of its own or none. A docked ship that is seen from there has another sky around it,
  and each of the two skies ends at the opening. When a ship is docked at a station and at
  another ship, its sky ends only at the opening into the station. The host tells the place in
  the galaxy only of the cell with the player's character. The game therefore keeps the last
  place that it heard of each cell. For a ship in which the character has not been yet, it takes
  the place for which the scene of the ship was made.
- The scene of a cell behind a doorway that is at most 30 m away from the character is
  spawned before the scenes of other cells for which nobody waits. It also takes the place
  of such a scene (`NetCells::look_into`).
- The doorways of the shown cell (`SeenDoorways` in `kjk_game::doorways`): the client works
  them out in each frame from the portals that the host told with the cell
  (`net::session::client::Frame::doorways`). The host sends nothing more for them. Each
  doorway has the number of its portal, the cell behind it, the way from that cell to the
  shown one, and the place and the size of its opening. The ways are those of the pictures of
  the other cells at the same moment. A portal that is shut is not in this list. It is in a
  second one (`ShutDoorways`, from `Frame::shut_doorways`), as long as the client has the cell
  behind it. Nobody sees through a shut doorway, but the game can play the sounds behind it more
  quietly. The host does not send a cell because of a shut doorway alone. A doorway into
  a cell that the client does not have yet is only there when the portal itself says how the
  two cells lie to each other (`sim::Joint::Opening`).
- The loading screen: when a cell for which the character waits is not ready after
  4 seconds, the player sees the loading screen of its module. The same happens
  when the character is in a cell whose scene is not there.
- A scene that cannot be loaded again: when a scene was taken down and its second
  load fails, the client keeps the level of the cell. The game tries the scene
  again after 2 seconds, and at most 3 times. The tries start over when the
  character waits for the cell or comes into it. When the character is in the cell
  and the last try failed, the session ends with a message.
- A cell of open space (`CellPlace::Space`): the host names the area whose vehicles and
  star systems the cell has, which is the one that its ship left. The game takes the level of
  that area and removes everything that has a place. It loads the area for this only when it
  has never had it. The scene has nothing but the sky. The sky is painted for the place that
  message 34 tells, and it is painted again when the host tells another place. The host tells the
  place only of the cell with the player's character. The game makes the scene of another cell for
  the last place that it heard. This is the right one for a docked ship, so its stars do not change when
  the player steps into it.
- The room inside of a ship (`CellPlace::Inside`): the host names the record of the ship, and
  the area as for a cell of open space. The game makes the walls and the windows from the
  record. The scene also has the sky and the light of the star. The player also gets the
  cell in which the ship flies, and the game draws the ships and the shots of that cell
  outside of the windows. The scene of that cell itself stays hidden until the player sits
  down in a seat again.
- A place that only a record names (`CellPlace::Record`) is a port that is built from
  records (`server_port`). The game builds the same port and draws it. When a character
  needs a record that the player's game does not have, the session ends with a message.
- Known limits: the client cannot tell the host that the scene of a cell is gone. The
  host then opens the doorway, and the player sees a loading screen. When the
  player goes into a cell before its pipelines are made, the surfaces that need them
  are missing for up to 1.5 seconds. A hidden scene that is made while the player
  changes the texture size or the texture filter can keep the old setting.
- What a run writes: `net.json` has under `cells` how often the player came into
  another cell, how many of the scenes were spawned before, and how often there was
  a loading screen. Under `crossings` it has the times of the frames around each
  crossing. They are the frames before it, those in which a hidden scene waited for
  its entities, the one that shows the cell, and those of the second after it.
  `rebuilt.txt` has a line `cell <cell> <epoch> <tick> <check>` for each snapshot of
  a cell.

The space stage has a host inside of the player's program (`kjk_game::own_host`), and the
player's own game joins it. `kjk net host-space` is the same host without a picture. The ships
can leave the stage and travel (`docs/VEHICLES.md`). `space_stage` in the tests of `rig` flies its
universe without a network.

`kjk net host-cells` is a host without a picture for such a game. It runs two
modules as two cells and makes a doorway between them, because no module has one.
`cargo xtask duo --cells` starts it with three headless games. Each player walks
through the doorway and back three times. The second one has a slow disk and a bad
link. The third one turns round at once after each way. The run compares the
players' snapshots with the host's worlds, and it measures the work of each tick in
the replay of the host's recording. It fails when a player saw a loading screen,
when a scene was not spawned before its crossing, and when a frame around a
crossing was too long.

## People behind a doorway (`game::behind`)
A player sees the people of another cell through an open doorway, and hears them. The
host sends nothing more for this. The client already has the snapshots of the cells that
are close to the character.

- People: `bring` puts the people behind the doorways of `SeenDoorways` into the snapshots
  that are drawn, at the places where they are seen from here (`sim::SeenPeople`). It takes
  the snapshot of the same tick. Every view then draws them like the people of the shown
  cell, with their clothes, their weapons, their wounds, their names, their shots and
  their sounds. Only the view has these snapshots. The snapshots of the sim, of a save and
  of the network never have them.
- The host sends a cell in which nothing changes only a few times in a second. This is so in the
  shown cell while the player stands still and nobody else moves there. The picture then follows
  the ticks of the cell behind the doorway, because its snapshots are closer together. For these
  ticks `bring` uses the last snapshot of the shown cell again. So the people behind the doorway
  move smoothly, and the views get every new snapshot of their cell once and in order.
- Whoever is in the snapshots of both cells for a tick is drawn once, by the shown cell.
- The snapshots of the host can still have the own character in the cell before for up to 0.4
  seconds after a step. The own character is always drawn as somebody of the shown cell
  (`People::came_through`), so the opening does not cut it.
- `bring` takes the people that it added out again before it adds those of the next frame. So a
  frame without a new snapshot, for example while the client joins again, has nobody twice.
- A doorway can have a shut door in the picture although the way through it is open. This is so while
  the scene behind it is loading. `DrawnOpen` has the doorways that are open in the picture. `bring`
  treats all others as shut. Nobody behind them can be chosen as a target, and their sounds are
  quieter and duller.
- Object numbers: an object has another number in each cell. A person from another cell gets
  a number that is at least 64 above those of the shown cell, and keeps it as long as
  possible, because a view finds the models of a body by this number.
- Doors, containers and dropped things there belong to the hidden scene of their cell. The
  views move them in that scene, from the snapshot of that cell.
- `Behind` is on each body, blade, shot, blast and effect that is in the other cell. The
  renderer draws such a thing only where the camera sees it through the opening. The mark
  follows the place of the thing, so a shot loses it when it comes through the doorway. A
  mesh with `OnBothSides` has things of both cells and is drawn without a cut.
- The hull of a ship ends in the plane of its port, and a part of it can stand out there. `Hulls` is
  on the entity above all hulls. The renderer can leave them out in the whole opening, so that the
  hull of a docked ship is no wall in the doorway. It also leaves out what stands out there when a
  camera close to the doorway sees it past the edge of the opening.
- The ship that is not drawn is the one that the camera is in. After a step the camera can be in
  the ship before for a moment. The ships outside of the windows keep their models at a step. They
  belong to the cell that is shown now (`left_scenes::join`), so the opening does not cut them as things
  of the other cell.
- Targets: the player can choose somebody behind an open doorway as a target. The line to them
  goes through the opening, and only the walls of the cell in which that part of the line
  is can block it. The people in the seats of a ship are still no targets from its rooms.
- The camera: the walls of the shown cell stop it up to the opening, and the walls of
  the other cell stop it behind the opening. An area can have a camera style of its own. After a
  step the style changes over one second, and the distance that the player chose stays.
- Conversations: somebody who talks behind a doorway moves and is heard as they are in their own
  cell. The words are not in the player's dialogue window, there is no music for them, and
  they ask the player nothing. When one of the two people of a conversation goes into
  another cell, the conversation ends there, and its script for a broken conversation runs.

**The step through the doorway.** `SceneSwap::step` says that the character went through a
doorway which the player saw. It has the way from the places of the old cell to those of
the new one.

- A view that keeps something of the scene asks `SceneSwap::step_since`. With a step it
  moves what it keeps along the way and goes on. The camera, the animations, the lightsabers, the
  target, the shots, the effects and the sounds do this. Without a step it starts over. This is so
  after a loading screen, and after a crossing through a doorway that was not seen.
- Each scene has its own bodies. The people who can be seen after a step get their bodies,
  clothes and weapons in the hidden scene in advance (`Expected`). At the step the body in the
  new scene takes over the pose of the one in the old scene, and `Twins` says which entity takes
  the place of which.
- The bodies in a hidden scene are hidden, and the step shows them again (`InScene::reveal`). Somebody
  in a disguise has two bodies in a scene, their own and that of the disguise. The same frame hides
  their own body again, so the bodies are shown at once and not with a command, which would run later.
- The camera can still be in the cell that the character has left. The doorway is then seen
  from its other side.
- With the Classic controls, the body turns separately from the heading of the player's keys. The
  sim turns both at a crossing (`MotionState::heading`), so a character who runs towards the camera
  goes on in the same direction.
- The scene of a ship has its own lights, with the star as it was when the scene was made. Two docked
  ships do not look the same way. So `space_view` turns the star for the shown ship after the lights
  of a new scene are there and before the shader gets them.
- The client works out the own character ahead of the host (`OwnView::presented`), and the
  snapshots of the host are up to 0.4 seconds older. After a step they still have the character in the old
  cell. The camera, the cut at the opening and the choice of the ship that is not drawn need the place
  where the character is drawn. They take it from `OwnView::drawn_feet` while the shown cell has a
  doorway.
- A dump has the fact `doorways`. It lists the doorways of the shown cell with their places, and
  it says whether the scene behind each of them is there and who is drawn behind which doorway.
  The log says when a step through a doorway let the views go on.
- Without a doorway, `bring` changes no snapshot and copies none. The probe group
  `people behind doorways` measures its time.

Known limits:

- A cape and a hilt on a belt start their movement again at a step. The marks on a body and the
  cut of a severed body are gone after it. A body that stays on the floor after the sim has
  removed it is gone too.
- The host tells sounds of scripts and explosions of mines only for the cell of the player's
  character. Those behind a doorway are neither seen nor heard.
- The player can talk to somebody behind a doorway, or use an item on them, only after the step.
- The mods with a screen of their own hear of a step as of every other change of the scene.

## Several universes of one server (`sim::handoff`, `universe_host::ferry`)

A server can run several universes, for example one for each planet. A ship goes from one
to another with everybody and everything aboard. A character can also go alone. This is
called a handoff. `UniverseHost` carries it out, and the players then connect to the
server of the other universe. The program `kjk-server` starts such servers
(`docs/SERVER.md`, which also lists what is still missing under "Limits").

- **Numbers.** The universes of a server divide one set of numbers for characters, items,
  effects, ships and parts. Each universe assigns only its own range (`IdShare`). A ship
  therefore keeps its number, and nothing in the other universe has the same one. The
  permanent number of a character or a ship (`UniverseId::of`) follows from this number. A
  log should have the permanent one (`DeferredModEvent::permanent_ids`). A server
  can have at most 1,024 universes. `Universe::join_server` assigns a universe its range, and
  `Universe::of_server` makes a new universe without players.
- **Leaving.** `Universe::hand_off` takes the ship, its inside, its crew and its shots out
  of the old universe. The things, the experience, the looks and the `lifetime = "game"`
  mod component rows of the crew and the ship go along. When
  each player has credits of their own, those go along too, and so does money of mods that
  belongs to somebody aboard. What belongs to a group of players goes along with the last
  player of the group who leaves the universe (`docs/modding-sdk/campaign.md`, "Things of a
  group"). The party is a group too. A player who is away counts as one who is still there. A
  character that was stored because its seat was needed does not count. What belongs to the
  world stays, and so does the journal. A ship cannot go while it is docked, while a doorway
  leads into its inside, while it prepares a journey or flies within a star system. It cannot go
  either while somebody aboard talks, trades, wrestles or plays a companion, or while a trade of
  a mod with somebody aboard waits for an answer.
- **Arriving.** `Universe::take_in` brings the ship into a cell of the new universe. The
  host chooses the place, the seats of the players and the number of the ship's inside. The
  ship keeps its speed. When something is wrong, the universe says why and does not change.
- **Once and only once.** Each handoff has a number of its own. A universe remembers which
  numbers it has taken in, so nothing happens when the same handoff comes a second time.
- **Journeys.** `Universe::set_elsewhere` tells a universe which star systems and landing
  sites other universes have. A ship that jumps, lands or takes off to such a place is on
  its way in a cell of its own, which is nowhere. `Universe::bound_elsewhere` lists these
  ships for the host (`UniverseView::departing`). The host hands them off during the
  journey, and `Universe::arrival_of` says how they come into the other universe. There the
  ship goes on with its journey, and pirates can pull it out of the jump. At the end of the
  way the ship waits until the clients of its players are ready, but not longer than the
  rule `space.cells.handoff_wait_ms` says. The clocks of the universes have to
  agree. A ship that no host hands off stays in hyperspace.

### Areas inside of ships

The inside of a ship can be one or more areas of the game, as for the Ebon Hawk. The whole area then
goes along with the ship, and the first universe does not have it any more. The following things go
along:

- the characters of the players and of the game, the doors, the placeables and the encounters
- the variables, the timers and the waiting commands of the scripts of the area
- the items on the floor, in containers and of every character
- what the campaign knows of this area alone. This is whether its first scripts have run, whether the
  party can leave it, and where a player who comes back into it stands.
- a copy of what the players have explored of its map

What belongs to the world stays. These are the variables that all scripts share, the journal, the party
and the galaxy map. The scripts of the area use those of the new universe after the jump.

An area keeps the number that the host of each universe has for it. A universe has each area only
once. `Universe::take_in` refuses a ship with an area that is there already, also when the area is
stored (`HandoffRefused::AreaTaken`). It also refuses an area with the same name and another content.

The hosts settle before the ship leaves whether the other one can take the areas:

1. `Universe::areas_bound_elsewhere` lists the ships with areas that prepare a jump to another
   universe. The ferry writes the names of the areas into the folder as `<from>-<to>.asks`.
2. The other host loads the areas (`Cells::level_of`). Its ferry writes for each one whether it is
   ready, missing or taken, as `<from>-<to>.says`.
3. The ship leaves when all of its areas are ready. When one is missing or taken, the ship ends its
   journey and stays. The host reports `Passage::NoArea`, and `kjk-server` tells the players on board
   why. When there is no answer for 10 seconds, the ship leaves nevertheless. The other host then lets
   it in or turns it down, as it does with every ship.

While a ship is on its way between two hosts, a player on board has no character on either of them. The
drawn game stays in the cell that it shows until the next host has the character
(`NetCells::goes_to`). The area keeps its number, so the scene stays too.

An area inside of a ship cannot leave while somebody in it waits for another area. It cannot leave
either while another ship is inside of it.

### Ships on the way

`universe_host::handoff::Handoffs` keeps the ships on the way in a folder. A server that
stops at any moment has every ship exactly once when it starts again.

1. The old universe sends the ship out, and `Handoffs::send` writes it to the folder. The
   old universe takes the ship back when that fails. When the old universe is saved in a
   database, the host calls `Handoffs::hold_ship` instead. Nobody else can take a held ship.
   It is let go by the first save that knows that the ship has left.
2. The new universe answers. `Handoffs::receive` writes where the ship arrives and then
   takes it in. `Handoffs::decline` writes that the ship cannot come.
3. A ship that was turned down goes back with `Handoffs::take_back`.
4. The host calls `Handoffs::saved` after each save of a universe. The files of a handoff
   are removed as soon as the saves of both universes know it.

A universe that is loaded can be older than some handoffs. `Handoffs::recover` does them
again in the right order. It takes out ships that left after the save, and it brings in
ships that arrived after it. It has to be the newest save of the universe. A held ship that
the save does not know is removed, because in the save the ship has never left.

Without held ships, what happened between the last save and the departure could happen twice
or not at all. If somebody aboard paid somebody at the port and the server stopped before the
next save, the other universe had the ship with the smaller amount, and the port had lost the
payment. If somebody at the port paid somebody aboard, both of them had the credits.

Two processes can use the same folder, because each file is written by only one of them.
A file gets its name only after all of it is on the disk.

### The host and the players

`UniverseHost::sail_with` turns the handoffs on. It gets a `Ferry` and the address of each
other server. The ferry is a thread that reads and writes the folder, so a slow disk does
not stop the game. One ship after the other leaves or comes:

1. The host takes a ship on its way out of the universe between two ticks. The ferry writes
   it to the folder with the keys of its players. The players stay connected and see
   nothing new until the ship has arrived. With a database, the host then asks for a save,
   and the ship waits in the folder until the save is written.
2. The ferry of the other universe looks at the folder every 50 milliseconds and finds the
   ship. Its host chooses a seat for each player and keeps it with `Server::reserve`. A
   player keeps the number of the seat when it is free. The ship comes into the universe
   between two ticks, and the ferry writes the answer.
   With a database, that host asks for a save.
3. The first host sees the answer and waits until a save of the other universe knows the ship.
   Until then another process can have taken over that universe, and it can still turn the ship
   down. After that the first host sends the players to the other server. It remembers for a
   minute where they went.

The other host can refuse the ship, for example when too many players are there. It tries for 10
seconds and then turns the ship down. It turns the ship down at once when its game does not have the
inside of the ship (`Cells::level_of`). The ship comes back to its players, who are still connected. After 5 seconds it can
leave again.

Nobody else gets the seat of somebody aboard while the ship can still come back. This is also so
for a passenger whose player left the game before the ship left, and for a player who leaves on
purpose in the meantime. The host makes up a key for the seat of such a passenger, so the other
server keeps a seat for the character too. A seat is free again 60 seconds after the ship arrived
or came back, unless its player is there. On `kjk-server` the seats of a ship that arrived are kept
for good.

A seat whose player is gone still has the character of this player. The crew of a ship gets the
seats without a character first. When these are not enough, a player of the crew gets a seat with
such a character. `Universe::take_in` then stores this character in a cell of its own, with
everything that it has. Nobody can play it again. A universe keeps as many of these characters as
it has seats. When there is one more, the one that was stored first is removed for good.

A ship cannot leave while somebody aboard fights, trades or talks, or while the other server does not
run, and it can be turned down again and again. The host counts from the first try. After `cells.leave_wait_ms` in
`data/rules/space.toml` it ends the journey (`Universe::gives_up`). A ship in a jump comes out between
the stars. A ship on its way down to an area flies up again, and one on its way up flies down again.
The host reports this as `Passage::GaveUp`.

The host changes its universe first, and the ferry writes the change afterwards. In between,
the host does not copy the universe for the database, and no other ship leaves or comes. A
server that stops in this moment starts again as if the change had not happened. A ship that
cannot be written comes back at once. The recording has every handoff.

A server that starts again calls `Handoffs::recover` first. Then `Handoffs::kept_seats` says for
whom it keeps its seats. A player of the last save keeps the seat when it still has the same
character as in the save. A ship that came after the save can have brought another character into
the seat. Such a seat is kept for the player of that ship. When several ships came with the same
player, the last one counts. Players whose ship was turned down and came back after the save are
treated in the same way.

The last save can have less room than the universe had when a ship came. For example, a port
closed after the save, or another ship left. The ship is then on its way again, and its players
are still on the server that they came from. The host lets the ship in or turns it down, as it
does with every ship that comes.

The save also lists the players who left with a ship and may not know it yet (`Gone` in
`universe_host::storage`). Such a player connects to the old server again when it stopped
before it could send them away. `UniverseHost::remember_gone` sends them to the other server.
It keeps their old seats as long as their ship can still come back. Without this list they
would be new players and get new characters. The other server may not run yet at this moment,
so the host also knows the usual address of each server (`UniverseHost::set_homes`).

### Where the other servers are

Each universe can be in a process of its own. `universe_host::directory` tells the processes
where the others are. `Service` is the directory, a small service that all processes reach
over TCP. `Member` is a thread in each process that rents a universe from it.

- **Lease.** A process rents a universe for 5 seconds and renews that every second. When it
  stops, another process that waits for the universe gets it.
- **Addresses.** The answer has the address of each universe, to which its players connect.
  The process passes them to `UniverseHost::set_addresses`.
- **Clock.** The answer also has the tick that the whole server has come to. The process
  passes it to `UniverseHost::follow`, and the host is then up to 2% faster or slower until it
  has the same tick. A universe cannot take in a ship that left at a later tick than its own.
- **Without the directory.** A process that cannot reach the directory goes on with what it
  heard last. `Database::claim` makes sure that only one process writes a universe, so the
  directory does not have to. A directory that starts again learns everything from the
  processes. In its first 3 seconds it rents a universe only to a process that had it already.
  Without this rule, a process that waits could get the universe of one that runs.
- **Secret.** The directory and the processes use the same secret. Each message has a checksum
  that needs the secret, so nobody else can send players to a wrong address. The messages are
  not encrypted.

A player who is in the same process as the server cannot go to another server. So this is
only for servers without a player of their own. The program `kjk-server` is such a server
(`docs/SERVER.md`).

### New players of a running server

A universe that was made for a server begins without characters of players. When a player has
joined a seat that has no character, the host asks `Cells::new_character`. The answer says in
which cell and where the character begins, and it has the character's sheet. The host then adds
the character between two ticks (`Universe::add_character`). When the answer is none, the
player has no character, and the host asks again after a second.

A player who comes back gets the same seat and the same character. `Server::is_new_in` says
whether the player of a seat is a new one. When a new player gets the seat of a player who
left for good, the new player gets the character that is still there.

The checks are the groups `two universes`, `jumps between servers` and `new players` of
`kjk sim probes`. The group `new players` checks who gets a new character. The group `jumps
between servers` also plays whole sessions with two servers and two
players. In one of them the players follow their ship to the other server. In the others the
ship is turned down, the disk does not work, or the other server stops when the ship has
just arrived. Some of these sessions have a ship with two areas inside, which the check makes up. In
two of them the other server lacks an area or has it already. One check of the first group stops the server at each place where it writes
something, and another one lets three ships fly between three universes that stop again and
again.

## Saving a universe while it runs (`universe_host::keeper`, `universe_host::storage`)

A host can write its universe into a database while the players play. The game goes on
during that time.

- **Copy.** `Universe::checkpoint` copies the universe between two ticks. The thread of the
  simulation does nothing else for a save. The largest copy in the checks took 0.10 ms.
- **Rows.** A universe is saved as rows (`RowKey`, `Rows`). There is a row for the head, for
  each cell and for each row of the campaign tables of mods. `UniverseHead::changes` finds
  the rows that differ from the last save, and `UniverseHead::from_rows` makes the universe
  again.
- **Commits.** A `Commit` has all rows that changed in all cells since the commit before it,
  so nothing can be in two places in the database. It also names its reasons, such as a
  trade or a docking, the players whose seats are kept, and the players who left with a ship.
- **Pace.** `Pace` says when the universe is written. That is at least 30 ticks after the
  last time when something important happened, and 30 seconds after the last time in any
  case. A server that stops at once can lose what happened since the last commit.
- **Database.** A project implements the trait `Database` for its own database. kjk has
  `InMemory` and `Files`. `Files` keeps the commits in a folder, and it can go back to an
  older commit.
- **One writer.** `Database::claim` grants a process the universe with a new term. The
  database refuses the commits of the process that had it before. That process then gets
  `Kept::Superseded` and stops the universe.
- **After a failure.** When a commit fails, nobody knows whether the database has it. The
  next commit has the same number and every row, and it replaces the other one.
- **Seats.** `Server::seat_keys` lists the players, and `Server::reserve` keeps their seats
  after a new start. A `SeatKey` is a hash of the player's secret token. So nobody can take
  a seat with what is in the database.

`UniverseHost::save_with` starts a keeper, `save_soon` asks for a commit, and `save_now`
writes one and waits for it. What became of each copy is a `HostEvent::Kept`. The checks are
the group `saved universes` of `kjk sim probes`. The sessions `a server that stops at once`
and `a universe that another process takes` of `kjk net probes` check it with players.

## Mod component bandwidth and limits

Synced mod components (`sync = "all_peers"`) are XOR-diffed per snapshot frame in `Parts::mod_components`. To keep co-op traffic within the game's framing and bandwidth budgets, profile mount (`session::mod_hooks::resolve_components`) and `kjk mod check` enforce three hard caps. They count for each kind of entity separately. The kinds are characters, crafts and objects, and `on` in `[components.<id>]` says which of them a component is for:

- At most **32 bytes per entity** of `all_peers` components for any single mod (`MAX_MOD_ALL_PEERS_BYTES_PER_ENTITY`).
- At most **96 bytes per entity** of `all_peers` components across all mods in a profile (`MAX_TOTAL_ALL_PEERS_BYTES_PER_ENTITY`).
- At most **4,096 bytes per entity** of `authority_only` components across all mods in a profile (`MAX_AUTHORITY_ONLY_BYTES_PER_ENTITY`). Each mod can count on 512 of them. A mod that declares more gets a warning from `kjk mod check`, and the error of a profile that needs too much names only the mods above 512 bytes.

At runtime, the host emits a rate-limited `ServerEvent::ModComponentBudget` warning (at occurrences 1, 10, 100, ...) whenever a single mod's changed component sections exceed 1,024 bytes on a snapshot frame (`MOD_COMPONENT_FRAME_WARN_BYTES`). `kjk net bandwidth` reports each mod's component sections under its own `mod component: <mod_id>` group.

Measured in 3-player LAN sessions (`seats = 3`, 125 Hz sim, 62.5 Hz snapshots, `crates/approved_tests/tests/suite/phase2b_bandwidth.rs`):

| Case | Entities | Downlink (mean / max) | Added by mod | Avg frags/frame | Single-datagram |
|---|---:|---:|---:|---:|---:|
| Baseline 3-player fight (proving ground, no mods) | 5 | 9.85 / 9.85 KB/s | — | 1.00 | 100.0% |
| 3-player fight with Sith Bleed (proving ground) | 5 | 9.83 / 9.87 KB/s | ~0.00 KB/s | 1.00 | 100.0% |
| Baseline 20 characters (arena, no mods) | 20 | 21.79 / 21.87 KB/s | — | 1.00 | 100.0% |
| Sith Bleed, 20 characters bleeding (8 B timestamps) | 20 | 21.82 / 21.91 KB/s | +0.03 KB/s | 1.00 | 100.0% |
| Baseline 160 characters (arena, no mods) | 160 | 99.82 / 100.48 KB/s | — | 2.01 | 0.0% |
| 160 chars, 32 B `all_peers` changing every tick (incompressible) | 160 | 466.63 / 466.83 KB/s | +366.81 KB/s | 7.10 | 0.0% |
| 160 chars, 32 B `all_peers` changing once per second (1 Hz) | 160 | 111.06 / 111.72 KB/s | +11.24 KB/s | 2.16 | 0.0% |

One mod at the 32 B/char cap changing every byte every tick across 160 characters stays below 16 fragments/frame (7.10 avg) and uses unreliable fragmented datagrams (0 reliable deltas), though it adds 366.8 KB/s per client. Three mods simultaneously at the 96 B/char combined cap rewriting all 160 characters every tick (~15.4 KB/frame of component deltas plus ~1.6 KB/frame of entity deltas) would reach ~16 fragments/frame and spill onto the 256 KB/s reliable channel; per-connection throttling is intentionally not implemented because it would require per-client world views and break single-encoding and duo snapshot-hash verification.

## Sim-only handshake and reliable mod notices

Since protocol 17, the co-op handshake compares only simulation-affecting assets (`Fingerprint::sim_world` and `Install::sim_profile_digest`), simulation-affecting `RecordDB::sim_digest()`, sim mod inputs (`ModInputs::digest()` v2), and `[wasm]` modules. Stacked overlay module archives (`modules/*.mod` and `modules/*_dlg.erf`) are hashed across every copy in load order, `.rim` and `_s.rim` archives keep last-wins hashing, and `lips/*.mod` archives are hashed only when their ERF resource table contains a simulation-affecting resource type. Texture `.txi` and `.tpc` overrides hash `(stem, effective_additive)` only for stems whose effective additive flag differs from the install's stock layers (including a `.txi` that removes a stock additive flag), and each file's additive flag is cached in a companion additive cache file beside the fingerprint cache by path, size, and modification time using a header-and-trailer TPC reader. Mod `streamwaves/` and `streamvoice/` folders stay out of the join digest just like base and Workshop voice folders, with area entry catching duration mismatches via `Mismatch::Voices`. Presentation-only mods (`ui`, `view_wasm`, and presentation-only textures or audio) do not alter the sim digest, while local collision, template, and patcher caches use the full content digest of every active layer (`Install::full_profile_digest`, `Install::world`, and `Install::fast_world_digest`). A guest can run client-only companion mods without matching the host's UI setup.

`Credentials` sends a fixed 34-byte `ClientModsSummary` (`count: u16` and a 32-byte BLAKE3 digest of the sorted, lowercased client-only mod IDs) instead of mod names, so `Connect` stays within `MAX_DATAGRAM` (1,120 bytes) even when a guest runs 16 or more client-only mods. After a connection is accepted, a guest with client-only mods sends their display IDs on the reliable stream in `Message::ClientMods` (wire ID 25) so the host's lobby can list them.

`Welcome` includes `allow_client_mods: bool`. The host defaults `allow_client_mods` to `false` on duel and other player-against-player stages (`FriendlyFire::Full`) and to `true` on co-op stages (`FriendlyFire::Off` and `FriendlyFire::Area`). A host can override the default with `kjk host --allow-client-mods=true` or `--allow-client-mods=false`. When `allow_client_mods` is `false`, the host refuses any remote guest whose `ClientModsSummary::count` is above 0 with `Refusal::ClientMods` (wire code 15, with the count), the refused guest lists its own active client-only mods in the refusal message, and the host does not mount its own `[view_wasm]` mods. A player who is alone in the game always has `allow_client_mods = true`.

The lobby of a project with `guests = "character"` has a flag after `ja_assets` that says so. The playing code 3 of a slot means that its player has a character of their own.

Since protocol 22, `Welcome` and `Lobby` also have the field `ja_assets: bool`, and each lobby `Slot` has the field `has_ja: bool`. The lobby itself never requires Jedi Academy so players with and without Jedi Academy can gather together. A host with Jedi Academy can cycle Combat Rules between Jedi Academy, Advanced, and Classic KOTOR (No JA); a host without Jedi Academy is locked to Classic KOTOR (No JA). If a JA-enabled mode is selected while any joined guest lacks Jedi Academy, Start is blocked until the host switches to Classic KOTOR (No JA). When the session begins, `Server::begin` re-checks every lobby guest's stored credentials against the session's final credentials (which include Jedi Academy only when `ja_assets` is `true`). When `ja_assets` is `false`, both the host and every guest load strictly JA-free Classic KOTOR stand-ins so their animation digests and presentation match.

Authority-only discrete mod events (`Notice::Mod`) are packed per seat per tick into one reliable `Message::ModNotices` (wire ID 24, exempt from `needs_settled_ring`) that includes the tick, the scene epoch, and up to 16 notices. The host checks per-mod notice payload bytes per seat per tick against `MOD_COMPONENT_FRAME_WARN_BYTES` (1,024 bytes) for `ServerEvent::ModComponentBudget`. While a seat's connection has queued control messages, at least 128 reliable messages in flight (half of `MAX_IN_FLIGHT`), or at least half of `MAX_WINDOW_BYTES` in flight, the host drops that seat's mod notices, counts the drops in `ConnectionStats::mod_notices_dropped`, and emits `ServerEvent::ModNoticesDropped` at most once per second per seat. Every server control message (`Welcome`, `Level`, `Installing`, `Hold`, `Installed`, `Resume`, `Notice`, `Screen`, `Sound`, `Explosion`, `Lobby`, `Start`, `Closed`) uses a 64-entry per-connection FIFO queue flushed ahead of keyframes, save copies, and mod notices when the reliable window is full, and the host disconnects the peer if its control queue stays blocked for 4 seconds or overflows. On the guest side, `Client` drops any `Message::ModNotices` whose epoch does not match the current scene epoch, and `IncomingModNotices` releases each current-epoch batch when the presented snapshot reaches that batch's tick.

## Commands
```bash
kjk net probes | kjk net codec          # the core (with seats: breaks, timeouts, takeovers, actions across installs); the snapshot codec
kjk net bandwidth HOST/inputs.kjkr [--back 2,10,20]  # a client's KB/s, by kind and field
kjk net session [--only NAME] [--soak-minutes 10]   # sessions in virtual time
kjk net margins [--rtt 100,200] [--only NAME]       # sessions with each set of clock margins, compared
kjk net feel HOST/net.json PLAYER/net.json          # net-feel.md
kjk host --stage end_m01aa --arrive wp_player01 [--seats 3] [--guests companions|avatars] [--follow TAG] [--port 29170] [--password P]
kjk host --load 0001 [--seats 3]   # host a save (`KJK_SAVES`) instead of a stage; its guests take its companions
kjk host --stage end_m01aa --steam   # Steam friends join too, no port forwarded
kjk join steam:76561197960287930    # or a hosting Steam friend's name: kjk join "Bastila"
kjk host --stage end_m01aa --relay [--relay-url URL]  # short join code (`XXX-XXX`), direct UDP hole-punching
kjk join K7P-4MX [--relay-url URL]                     # or `code:K7P-4MX`
kjk join 127.0.0.1 --made scout:po_pfha2:Mira   # with a character of your own, on a host with --guests avatars
kjk join 127.0.0.1 --bring 0001   # with the main character of your save 0001, in a project with [session.newcomers]
kjk join 127.0.0.1[:29170] [--password P] [--moves …] [--plan-delay S] [--trace own.csv] [--headless --cmds '…']
#   --password: the command line only for now (the menu's host and join screens have no field for it)
cargo xtask duo [--netem …] [--connect ::1] [--plan-delay 35] [--profile HOST] [--guest-profile GUEST]   # or: make duo
#   host + player as processes: rebuilds, replay, installs, avatars, net-feel.md
cargo xtask duo --stage duel   # two Jedi facing off, fighting
cargo xtask duo --cells [--modules korr_m33ab,tat_m17aa] [--rounds 3]   # three games walk through a doorway between two modules
kjk net cells [--only bad_link --minutes 10 | --only hostile_cells --seed 1..200]   # the long experiments with several cells
kjk net client-time | kjk net host-time   # the work of a client's frame, and of a host's tick, with several cells
kjk net pilot SPACE.kjkr INTERIOR.kjkr --ping 250 --count 300   # the time of one correction, with recordings of two modules
kjk net crafts [--ships 64,300] [--loss 5%]   # the bytes that one player gets in a battle with many ships
kjk net places [--game k1|tsl] [--modules A,B]   # the time of a host's tick when every player is in a module of their own
kjk net snapshot-time RECORDING.kjkr   # the time of each step from a snapshot to the world that a client restores
kjk net host-space   # hosts the space stage without a picture; the players join with `kjk join`
cargo xtask refusals [--old-build PATH]   # each refusal, as processes
```
