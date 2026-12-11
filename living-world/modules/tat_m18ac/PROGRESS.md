# Progress — `tat_m18ac` (Tatooine - Eastern Dune Sea)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 7 |
| Active choreography assigned | 1 |
| `do_not_touch` | 6 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tat_m18ac (7 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c00_tat18_hunter_01 | Hunter | casual_idle_variety | tense | The Hunter waits impatiently in the Eastern Dune Sea for the Krayt Dragon. |

## Flagged for Neon

- The four dewbacks and the Krayt Dragon are scripted beasts, so they stay do_not_touch and keep their engine behavior.
- Komad Fortuna is scripted (the Krayt Dragon hunt scene), so he stays do_not_touch.
- The Hunter's line "I'm tired of waiting" reads as impatience rather than injury, so the idle default was chosen instead of injured_or_exhausted. No placeable sits within range of him, so no prop preset applied.
