# Progress — `154har` (Harbinger - Command Deck)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 1 |
| Active choreography assigned | 1 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 154har (1 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_darthsion` | Darth Sion{cut scene} | `guard_watch` | subdued | Darth Sion stands watch on the command deck of the Harbinger, brooding amid the corpses of fallen Sith. |

## Flagged for Neon

- Darth Sion's name carries a `{cut scene}` marker, but the scene dump lists no script lock and no matched routines, so he gets a quiet watch behavior instead of staying `do_not_touch`.
- He is surrounded by corpse placeables (not NPCs), which grounds the subdued, brooding tone.
