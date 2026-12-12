# Progress — `204tel` (Citadel Station - Residential 082 West)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 16 |
| Active choreography assigned | 7 |
| `do_not_touch` | 9 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 204tel (16 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c09_telf01s` | Telosian{F01s} | `pair_conversation` | casual | The Telosian woman stands face to face with a fellow resident and trades small talk about the war-inflated prices in the Outer Rim. |
| `c12_telf01s` | Telosian{F02s} | `pair_conversation` | casual | The Telosian woman stands face to face with a fellow resident and trades small talk about Czerka's arrival and the new jobs it created. |
| `c14_ond_dip` | Onderon Diplomat | `sit_relax` | subdued | The Onderon diplomat waits between audiences on a bench in the residential lobby while his diplomatic corps is ordered home. |
| `c05_204_habat` | Chodo Habat | `casual_idle_variety` | subdued | Chodo Habat stands in his apartment and weighs the restoration project's troubles with Czerka. |
| `c11_203_moza` | Moza | `casual_idle_variety` | subdued | Moza stands near the apartment entrance and keeps watch over the Ithorian community's plight. |
| `c06_204_ith_rec` | Greeter{Ithorian} | `casual_idle_variety` | casual | The Ithorian greeter stands at the entrance desk and welcomes visitors to the residential complex. |
| `c15_ith_plant` | Ithorian{Plant} | `casual_idle_variety` | focused | The Ithorian vivarium caretaker tends the plants and keeps watch over the vivarium's security system. |

## Flagged for Neon

- The five `Ithorian{Mobile}` NPCs (`c00_com_ith` through `c04_com_ith`) are wandering
  non-humanoids with no fixed post, so they were left `do_not_touch` to the engine.
- Chodo Habat, Moza, the greeter, and the vivarium caretaker are non-humanoid Ithorians, but
  each is a prominent stationary character with a clear post, so they earned the
  `casual_idle_variety` exception rather than staying `do_not_touch`.
- The Onderon diplomat sits on a bench because a clear seat-like bench is within 2.5 m; this
  is a judgment call about a waiting diplomat rather than a scripted action.
