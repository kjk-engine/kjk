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
- All places go on once a second, also those where the player is not. When the campaign's clock
  goes forward, for example with the console command `skiptime 120`, the mod catches up.

The mod shows how a system works. It has a function that runs at a fixed rate
(`[wasm.system]`), work that goes on in the next call, a table that is a part of the save
(`[tables.markets]`), and a hook for prices. The guide is in `docs/modding-sdk/tier3-spec.md`.

Build the module with `kjk mod build samples/mods/dynamic-economy`, and add the folder to a
profile.
