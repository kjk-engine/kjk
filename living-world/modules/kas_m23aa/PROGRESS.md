# Progress — `kas_m23aa` (Kashyyyk - Village of Rwookrrorro)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 15 |
| Active choreography assigned | 1 |
| `do_not_touch` | 14 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK kas_m23aa (15 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c03_kas23_wookgua_01` | Wookiee Guard | `guard_watch` | tense | The guard watches the village square and tells outsiders what Great Chuundar has allowed them, so he mans his post with a tense guard watch. |

The other 14 NPCs are Wookiees locked by script routines (moving, patrolling, or playing
animations), so the validator requires them to stay `do_not_touch`. The village is almost
entirely script-driven; the guard is the only staged character.

## Flagged for Neon

- Nothing to flag.
