# Faction Ledger (`samples/mods/faction-ledger`)

This mod for KOTOR 2 adds three guilds, the Dock Guild, the Smugglers and the Salvagers. Each guild
has three ranks. Most of the mod is a script. Only the prices need a small module in Rust.

**What the player sees**

- `Shift+L` opens the Faction Ledger. The upper list shows the guilds, the rank of the player in
  each of them, the fame and the infamy. The lower list shows the ranks of the chosen guild and
  the fame that each rank needs.
- "Join" makes the player a member with the lowest rank. The Dock Guild and the Smugglers are
  enemies, so nobody can be a member of both.
- A member gets 10 fame with the own guild for a kill, and 2 fame for a trade with a merchant.
- "Rise in rank" asks for the next rank. The second rank needs 50 fame, and the third one needs
  200. The highest rank of the Dock Guild is Dock Master, and a character with more than 100 infamy
  cannot have it.
- Merchants sell to a member for less. The first rank saves 5 percent, the second one 10 percent
  and the third one 15 percent.
- A member of the Dock Guild is an enemy of the Smugglers, and the other way round. The file
  `repute.2da` of the game stays as it is.
- The Dock Guild has a speeder. Every member can sit in the back, and the pilot has to be a Dock
  Warden or a Dock Master. The console command `vehicle dock_speeder` puts one next to the player.
- In co-op each player has their own ledger, their own ranks and their own prices.

**What the mod shows**

- `records/guilds.rec.toml` has the guilds and the ranks. The game checks the fame for a rank, so
  the script only asks for the rank and says what the answer was.
- `records/speeder.rec.toml` is the speeder. The fields `faction` and `rank` of a seat say who can
  use it.
- `ui/screens/ledger.toml` is the screen. It has two tables. A press on a guild fills the second
  one.
- `scripts/ledger.rhai` fills the tables and hears the buttons. When the fame of a player changes
  while the ledger is open, it sends the new rows.
- `wasm/src/lib.rs` is the module. Its function `kjk_price_quote` asks for the rank of the player
  and lowers the prices.

The guides are `docs/modding-sdk/factions.md`, `docs/modding-sdk/screens.md` and
`docs/modding-sdk/tier3-spec.md`. Build the module with `kjk mod build samples/mods/faction-ledger`,
and add the folder to a profile to play with it.
