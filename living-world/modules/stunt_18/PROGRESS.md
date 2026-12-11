# Progress — `stunt_18` (Untitled)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 3 |
| Active choreography assigned | 1 |
| `do_not_touch` | 2 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_18 (3 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_darthmalak` | Darth Malak | `casual_idle_variety` | tense | Darth Malak stands alone in the test room with confrontational lines and keeps a tense idle. |

## Flagged for Neon

- This is a stunt/test module ("Untitled"), so Darth Malak is the only active character and
  gets the safe idle rather than a role-specific preset. The two War Droid Mark V units are
  non-humanoid and stay `do_not_touch`.