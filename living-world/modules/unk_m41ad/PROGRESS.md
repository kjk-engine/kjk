# Progress — `unk_m41ad` (Unknown World - Temple Exterior)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 12 |
| Active choreography assigned | 4 |
| `do_not_touch` | 8 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK unk_m41ad (12 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c05_g_brakatan04` | Rakatan Elite Warrior | `guard_watch` | tense | An armed Rakatan Elite Warrior keeps watch over the temple exterior approaches. |
| `c06_g_brakatan05` | Rakatan Elite Warrior | `guard_watch` | focused | An armed Rakatan Elite Warrior holds a watchful post beside the zone controller at the temple's edge. |
| `c07_g_brakatan02` | Rakatan Warrior | `guard_watch` | subdued | An armed Rakatan Warrior stands a calm, watchful post among the temple warriors. |
| `c08_g_brakatan07` | Rakatan Warrior | `guard_watch` | casual | An armed Rakatan Warrior stands at ease on guard near the young rancor. |

## Flagged for Neon

- Two of the warriors face each other at 3.66 m and 3.70 m, just outside the 3.5 m pair
  range, so no conversation pair was formed. The four tones were varied to keep the
  crowd-uniformity rule clear inside the warrior cluster.
- The zone controller beside one elite warrior is an area trigger rather than a workable
  console, so `work_console` was not used there.
- The six rancors and two gizkas are non-humanoid and stay `do_not_touch`.
