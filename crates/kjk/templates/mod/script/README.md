# {{NAME}} (`{{ID}}`)

This mod is a script. Merchants give back 10 credits for each 100 credits that the player spends.

- `mod.toml` names the script and the events that it hears.
- `scripts/main.rhai` is the script. It is written in the language Rhai, and it is an ordinary
  text file.

Check the mod after each change. An error names the file and the line.

```sh
kjk mod check .
```

To try it, add the mod to a profile and buy something. The console command `mods costs` shows
whether the script ran, and what it cost.

## Other ideas

- Hear other events, for example `character.died`, `quest.stage` or `trigger.entered`. Add the
  name under `[events.subscribe]`, and look at `ctx.topic` in `on_event`.
- Bring creatures into an area with `spawn_encounter`, or keep a table in the save.

The page `docs/modding-sdk/tier2-spec.md` of kjk lists all events and functions. The page
`docs/modding-sdk/campaign.md` describes tables, trades and creatures.
