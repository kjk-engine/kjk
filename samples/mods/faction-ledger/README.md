# Faction Ledger (`samples/mods/faction-ledger`)

This mod for KOTOR 2 adds three guilds, the Dock Guild, the Smugglers and the Salvagers. Each guild
has three ranks. The mod is a script and needs no compiler.

**What the player sees**

- `Shift+L` opens the Faction Ledger. The upper list shows the guilds, the rank of the player in
  each of them, the fame and the infamy. The lower list shows the ranks of the chosen guild and
  the fame that each rank needs.
- "Join" makes the player a member with the lowest rank. The Dock Guild and the Smugglers are
  enemies, so nobody can be a member of both.
- A member gets 10 fame with the own guild for a kill, and 2 fame for a trade with a merchant.
- "Rise in rank" asks for the next rank. The second rank needs 50 fame, and the third one needs
  200.
- In co-op each player has their own ledger.

**What the mod shows**

- `records/guilds.rec.toml` has the guilds and the ranks. The game checks the fame for a rank, so
  the script only asks for the rank and says what the answer was.
- `ui/screens/ledger.toml` is the screen. It has two tables. A press on a guild fills the second
  one.
- `scripts/ledger.rhai` fills the tables and hears the buttons. When the fame of a player changes
  while the ledger is open, it sends the new rows.

The guides are `docs/modding-sdk/factions.md` and `docs/modding-sdk/screens.md`. Add the folder to a
profile to play with it.
