# Dynamic Economy (`samples/mods/dynamic-economy`)

This mod changes the prices of merchants. It is written in Rust and runs as a WASM module.

- The mod keeps the stock of 20 places. In KOTOR and KOTOR 2 each planet is one place. Every
  place has five kinds of goods, which are weapons, armour, medicine, parts and everything else.
- A price follows the stock. With half of the usual stock it is double, and with double the
  stock it is half. The mod starts from the price that the merchant would ask or pay without it.
- Every 32 seconds on average, one kind of goods becomes scarce or plentiful in one of the
  places. Then the stock goes back to the usual one. Half of the difference is gone after 10
  minutes.
- An item that the player buys lowers the stock by 2 percent. An item that the player sells
  raises it by 2 percent.
- A ship that docks brings cargo. It raises the stock of other goods in that place by 5 percent of
  the usual stock. A vehicle that is destroyed there lowers it by the same amount.
- All places go on once a second, also those where the player is not. When the campaign's clock
  goes forward, for example with the console command `skiptime 120`, the mod catches up.

**The Market Terminal**

`Shift+M` opens a screen with the stock and the prices of ten places, which are the planets of the
game that the player plays. A price of 200 means that the goods cost double there. A mark stands
beside the place where the player is.

- The buttons below the table choose one kind of goods or all of them.
- "Buy" sells the player a medpac at the price of this place. The stock of medicine falls by 2
  percent then.
- In a game played alone the game stops while the screen is open. In co-op the game goes on, and
  every player who has the screen open gets the new numbers each second.

The screen is `ui/screens/market_terminal.toml`, and `wasm/src/terminal.rs` fills it. The guide is
`docs/modding-sdk/screens.md`.

**Prices for other mods**

A bounty mod, a mission board or a mod for trade in space can ask for the prices. The mod answers
the service `economy.market@1`. The method `quote` gets the name of an area and the template of an
item, with a space between them. Its answer is the price there in percent of the usual price. A
script asks like this:

```rhai
if service_has("economy.market@1") {
    let percent = parse_int(service_call("economy.market@1", "quote", "danm13 g_i_medeqpmnt01"));
}
```

**What the mod shows**

The mod shows how a system works. It has a function that runs at a fixed rate
(`[wasm.system]`), work that goes on in the next call, a table that is a part of the save
(`[tables.markets]`), and a hook for prices. The guide is in `docs/modding-sdk/tier3-spec.md`.

Build the module with `kjk mod build samples/mods/dynamic-economy`, and add the folder to a
profile.
