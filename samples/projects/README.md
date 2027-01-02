# Sample projects

A project is a game of its own that is made of mods and of the parts of kjk. This folder has four
small ones. They are examples to copy from, and they show that the public parts of kjk are enough
for four different kinds of games.

| Folder | Kind of game | Who plays |
|---|---|---|
| [`frontier/`](frontier/README.md) | The player owns a ship, carries goods between the stars and hunts pirates. The galaxy comes from a generator. | One player |
| [`wayfarers/`](wayfarers/README.md) | Every player has a character, a purse and a ship. The players look for places, land on planets and go aboard wrecks. | One player, up to six players, or up to 32 players on a server. The content is the same, and only the rules of the session differ. |
| [`gatelanes/`](gatelanes/README.md) | Factories make goods, and 60 groups of traders carry them through gates. Carriers launch fighters. | One player with up to two friends |
| [`settlers/`](settlers/README.md) | A world that runs all the time on a server, with many players. A program of the project approves every trade. | Up to 64 players |

Each project uses only things that every mod can use. These are records, screens, scripts and
`[session]` in `mod.toml`. Settlers also has a program in Rust, which uses the public functions of
the crate `kjk_server`. No project changes the code of kjk.

## Playing one

Frontier, Wayfarers and Gate Lanes need KOTOR 2, and Settlers needs KOTOR. A project is played with
a profile, which is a small file. This one plays Frontier from the root of this repository:

```toml
schema_version = 1
name = "Frontier"
game = "tsl"

[[layers]]
name = "game"
kind = "install"

[[layers]]
name = "frontier"
kind = "mod_folder"
path = "samples/projects/frontier"
```

Save it as `frontier.toml` in the root of the repository and run
`kjk --profile frontier.toml play --stage space`. The path of a mod counts from the folder of the
profile.

`kjk mod check samples/projects/frontier` says whether a project has mistakes.

## The rules of a session

A project decides about its sessions in the section `[session]` of `mod.toml`.
[`docs/modding-sdk/campaign.md`](../../docs/modding-sdk/campaign.md) describes every rule. The four
projects differ in these:

| Rule | Frontier | Wayfarers alone | Wayfarers together | Wayfarers on a server | Gate Lanes | Settlers |
|---|---|---|---|---|---|---|
| `seats` | 1 | 1 | 6 | 32 | 3 | 64 |
| `guests` | `nobody` | `nobody` | `character` | `character` | `companion` | `character` |
| Owner of credits and items | the group | the group | the character | the character | the group | the character |
| `clock` | `free` | `free` | `agreed` | `fixed` | `agreed` | `fixed` |
| `pause` | `anyone` | `anyone` | `host` | `nobody` | `anyone` | `nobody` |
| `defeat` | `load_save` | `load_save` | `safe_place` | `safe_place` | `load_save` | `safe_place` |
| `absent` | not set | not set | `sleeps_aboard` | `disappears` | not set | `disappears` |
| `trade_approval_s` | not set | not set | not set | not set | not set | 10 |

## Checks

CI plays all four projects on every change. The checks need no files of a game, and nobody has to
look at them.

```sh
cargo run --release -p vehicle_probes --features mods --example projects
cargo build --release -p settlers_host --features checks
cargo run --release -p settlers_host --features checks --example settle
```

The first command plays Frontier, Wayfarers and Gate Lanes. It also docks the ships of all four
projects at every other ship whose port takes them, because a wing or an engine that reaches further
than the airlock can keep two ships apart. Words after `--` choose some of its checks, such as
`-- wayfarers`. The last command starts three processes of the server of Settlers, and three players
connect to it. Each command ends with the exit code 0 when everything was right.

A check of a project also fails when a function of its script went wrong, and when the recording of
the game does not give the same result a second time.
