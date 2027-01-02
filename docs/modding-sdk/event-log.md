# The event log of a game

`kjk mod audit` lists everything that happened in a recorded game. The list has the events that
kjk tells mods, such as deaths, trades, dockings and changes of reputation. It also has the events
that mods send each other.

The command is for two kinds of people.

- Somebody who makes a mod sees which events the mod gets, and in which order.
- Somebody who runs a server can look up what a player did, for example after a complaint.

The command replays the recording. Every event happens again in the replay, so the list has no
gaps. The limits for the events of mods do not count for it. A game does not have to write a log
while it runs, and a recording that was made without a log has one too.

## Where recordings come from

kjk records every game that you play. The files are `flight-<n>.kjkf` in the folder of the run,
where the log `kjk.log` is too. A new file begins in each area. kjk keeps the file of the present
area and the file of the area before it, and it deletes the older ones. Copy a file that you want to
keep. The zip of a bug report (`docs/BUG-REPORTS.md`) has these two files as well.

The command also reads recordings with the ending `.kjkr`, for example the file `inputs.kjkr` of a
playthrough without a window.

`kjk-server` records its universes when its settings say so (`docs/SERVER.md`, "Recordings").

## Use

```sh
kjk mod audit flight-2.kjkf
kjk mod audit flight-1.kjkf flight-2.kjkf --count
kjk mod audit flight-1.kjkf --topic "faction.*" --topic character.died
kjk mod audit flight-1.kjkf --actor "player 1" --json --out player.jsonl
```

Name the profile with `--profile <file>` when the game had mods.

`kjk-server audit` does the same for a recording of a server. It has the options of the table below
too. The number of the universe and the settings of the server stand before them.

```sh
kjk-server audit 1 saves/recordings/universe-1/000000005417.kjkr server.toml --count
```

| Option | What it does |
|---|---|
| `--topic <topic>` | Only events with this topic. `faction.*` means every topic that begins with `faction.`. You can give the option more than once. |
| `--actor <name>` | Only events about this character, ship or object. It is a tag, the name of a vehicle record, `player 1` for the character of the first player, or a permanent number. |
| `--from <mod>` | Only events that this mod sent, by its id. `engine` stands for kjk itself. |
| `--from-tick <n>`, `--to-tick <n>` | Only events in this part of the recording. A second has 125 ticks. |
| `--count` | Prints how many events of each topic there are, and no events. |
| `--json` | Writes each event as one line of JSON. |
| `--out <file>` | Writes the list into a file. |

At the end the command says how many events it wrote and how much play it replayed. That line goes
to the error output, so it is not in the list.

With `--json` that line is a JSON object with `ok`, `events`, `topics`, `ticks` and `time_ms`. It
goes to the error output while the list goes to the screen. With `--out` it goes to the normal
output. When something goes wrong, `ok` is `false`, and `message` has the reason.

An AI tool that runs the command gets one JSON object with `--json`, because the events can have
texts from mods. `untrusted_metadata.log` has the first 200 lines of the list, and `more` says how
many others there are. The options `--topic`, `--actor`, `--from`, `--from-tick` and `--to-tick`
make the list shorter. With `--out` the whole list is in the file as always. Without `--json` an
AI tool gets the list as text, after a line that warns about the texts of mods.

## A line of the list

```
10.040 s  tick 1250  cell 0  character.died  actor n_rodian01 #4611686018427387916  other player 1 #4611686018427387905  tag=n_rodian01
```

The line has these parts.

- The time of the game, and the tick.
- The number of the cell. A game has more than one cell when players are in different places.
- The topic. The table under "Events" in `tier2-spec.md` lists the topics of the game. `campaign.md`,
  `factions.md`, `interactions.md` and `screens.md` describe the topics of their parts.
- `from <mod>`, when a mod sent the event.
- The two characters or things that the event is about, as `actor` and `other`. The number behind
  the `#` is permanent. It is the same in every save and on every server.
- The facts of the event. An event of a mod has its text or its bytes there.

A thing that is gone after the tick has only its number.

Each event is one line. A line break in a text of a mod is written as `\n`, and the other control
characters are written as in JSON.

The same event with `--json` is one line:

```json
{"tick":1250,"time_ms":10040,"cell":0,"topic":"character.died","sender":"engine","actors":[{"id":"4611686018427387916","name":"n_rodian01"},{"id":"4611686018427387905","name":"player 1"}],"facts":{"tag":"n_rodian01"}}
```

An event of a mod has `text` in place of `facts`, or `bytes` with hexadecimal digits when its
payload is no text. An event with less than two actors has `null` for the others.

With `--count` and `--json` each topic is one line, such as
`{"topic":"character.died","count":3}`.

## When the replay differs

A recording has checks of the game's state. The command compares them while it replays. When the
game is not the same as in the recording, the command names the tick, says up to which tick the
list is right, and ends with an error.

This happens when kjk has another version than the one that made the recording, or when the profile
is not the same. If both are the same, the file is damaged, or somebody changed it.

The checks are no signature. Somebody with kjk can make a new recording of a game that never took
place. So keep the recordings of a server where only you can write.

## For programs

A program in Rust that hosts games can read the same events while the game runs, with
`Universe::keep_mod_events` and `Universe::take_mod_events`. The state of the game stays the same
with it. `UniverseRecording::log_events` and `Recording::log_events` give the entries of this list
from a recording (`sim::event_log`).
