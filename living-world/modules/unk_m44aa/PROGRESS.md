# Progress — `unk_m44aa` (Unknown World - Temple Main Floor)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 31 |
| Active choreography assigned | 10 |
| `do_not_touch` | 21 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK unk_m44aa (31 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c05_darkjedi441` | Dark Jedi | `guard_watch` | tense | The Dark Jedi keeps a tense watch over the temple's main hall as a posted guard. |
| `c06_darkjedi442` | Dark Jedi | `guard_watch` | focused | The Dark Jedi keeps a focused watch over the temple's main hall as a posted guard. |
| `c13_darkjedim` | Sith Acolyte | `guard_watch` | tense | The Sith Acolyte stands a tense watch beside his post in the temple. |
| `c14_darkjedim` | Sith Acolyte | `guard_watch` | focused | The Sith Acolyte stands a focused watch beside his post in the temple. |
| `c17_darkjedim` | Sith Acolyte | `guard_watch` | tense | The Sith Acolyte stands a tense watch beside his post in the temple. |
| `c19_darkjedim` | Sith Acolyte | `guard_watch` | focused | The Sith Acolyte stands a focused watch beside his post in the temple. |
| `c21_darkjedim` | Sith Acolyte | `guard_watch` | tense | The Sith Acolyte stands a tense watch beside his post in the temple. |
| `c22_darkjedim` | Sith Acolyte | `guard_watch` | subdued | The Sith Acolyte stands a subdued watch beside his post in the temple. |
| `c23_darkjedim` | Sith Acolyte | `guard_watch` | casual | The Sith Acolyte keeps a casual watch from his post in the temple. |
| `c30_darkjedim` | Sith Acolyte | `inspect_prop` | subdued | The Sith Acolyte examines the temple computer at his post in the temple. |

## Flagged for Neon

- The two Dark Jedi (`c05_darkjedi441`, `c06_darkjedi442`) stand 3.1 metres apart but are
  not facing each other and carry no dialogue, so they get `guard_watch` with different
  tones rather than `pair_conversation`.
- The eight Sith Acolytes are all armed, stationary temple guards, so they get `guard_watch`
  with varied tones (tense, focused, subdued, casual). They are spread more than eight
  metres apart, so no two share the five-metre uniformity radius.
- Six acolytes stand within 2.5 metres of a zone controller (`c14` at 0.24 m, `c21` at
  1.24 m, `c13` at 1.5 m, `c17` at 1.94 m, `c30` at 1.98 m, `c22` at 2.46 m). If zone
  controllers read as consoles, Neon could reassign them to `work_console`; the validator
  only checks distance, so those assignments would pass.
- The acolyte `c30_darkjedim` gets `inspect_prop` on the temple computer at 3.31 metres,
  which is beyond the `work_console` two-and-a-half-metre range. Neon may prefer
  `guard_watch` for him instead.
- The Sith Master, the two Prototype Droids, and the four Patrol Droids are locked scripted,
  and the sentry droids, assault droids, heavy defense turrets, and the rusted droid are
  non-humanoid, so all twenty-one stay `do_not_touch` and the filler handles them.