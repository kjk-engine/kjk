# Progress — `stunt_55a` (Untitled)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 4 |
| Active choreography assigned | 2 |
| `do_not_touch` | 2 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_55a (4 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c02_wc03 | Sith Captain B | guard_watch | tense | Sith Captain B stands at attention among the posted Sith captains. |
| c03_g_sithcomm02 | Sith Captain | guard_watch | focused | A Sith Captain stands at attention among the posted Sith captains. |

## Flagged for Neon

- The module is named Untitled and is a stunt room, so the scene has no settled area identity.
- The two Sith Captain W models (c00_wc01, c01_wc02) are scripted cutscene movers, so they stay do_not_touch.
- The two eligible Sith captains stand 2.3 m apart and both face away from each other. A pair_conversation was possible by distance, but the brief prefers facing partners, so both were given guard_watch instead.
