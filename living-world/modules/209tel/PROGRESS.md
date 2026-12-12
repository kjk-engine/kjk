# Progress — `209tel` (Czerka Offices)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 11 |
| Active choreography assigned | 5 |
| `do_not_touch` | 6 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 209tel (11 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_203_lorso` | Jana Lorso | `work_console` | focused | Jana Lorso runs the Czerka Offices and works at the computer panel on her desk, pulling up maintenance records on the T1 unit. |
| `c02_203_t1n1` | T1-N1 | `work_console` | focused | The T1 unit stands at the Czerka mainframe and works at its console while its maintenance records are reviewed. |
| `c04_203_merc1` | Mercenary{Wander 1} | `casual_idle_variety` | casual | The mercenary loiters in the Czerka Offices and idles while talking about Azkul hiring mercenaries for Dantooine. |
| `c05_203_merc2` | Mercenary{Wander 2} | `casual_idle_variety` | subdued | The mercenary keeps to himself in the office area and idles quietly between jobs. |
| `c06_203_merc3` | Mercenary{Wander 3} | `casual_idle_variety` | casual | The mercenary wanders the Czerka Offices and idles while weighing whether Azkul is a good employer. |

## Flagged for Neon

- Two corpses, `c08_dead_duck_1` and `c09_dead_duck_2` (the dead Czerka security guards),
  are [ELIGIBLE] humanoid bodies with only greeting lines. They stay `do_not_touch` so the
  engine keeps them on the floor.
- `c02_203_t1n1` is the T1 unit, a story droid. The sheet does not tag it [NON-HUMANOID],
  so its rig passes the humanoid check and it earns `work_console` at the mainframe. If the
  rig check turns out to be wrong for this droid, leave it `do_not_touch` instead.
- The three mercenaries stand more than five meters apart, so no pair conversations were
  formed. Their tones were varied anyway.
- `c00_203_b4d4` and `c10_drdastro` are utility droids tagged [NON-HUMANOID], and
  `c03_czerka_employee` and `c07_czerka_employee` are [LOCK:SCRIPTED]. All four stay
  `do_not_touch`.
