# Progress — `tar_m03ab` (Taris - Lower City Apartments)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 9 |
| Active choreography assigned | 3 |
| `do_not_touch` | 6 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m03ab (9 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_calo032` | Calo Nord | `guard_watch` | focused | The bounty hunter watches the apartment block and takes an interest in the locals' progress. |
| `c01_rodian035` | Rodian | `casual_idle_variety` | casual | A Rodian worker stands between tasks in the apartment block. |
| `c02_rodian036` | Rodian | `casual_idle_variety` | subdued | The second Rodian stands quietly beside his fellow 3.8 m away. |

The other six NPCs are Black Vulkars, the Vulkar Gang Boss, and Selven, all locked by
script routines, so they stay `do_not_touch`. The two Rodians stand 3.8 m apart facing
away, so no pair formed.

## Flagged for Neon

- Calo Nord is a bounty hunter, not an estate guard. I staged him as a focused guard watch
  because he stands watchful and watchable in the block. Neon can confirm the post reads
  correctly for a hunter rather than a uniformed guard.
