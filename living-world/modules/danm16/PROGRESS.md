# Progress — `danm16` (Dantooine - Sandral Estate)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 17 |
| Active choreography assigned | 1 |
| `do_not_touch` | 16 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK danm16 (17 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_dan16_shen` | Shen Matale | `casual_idle_variety` | `tense` | Shen waits in the estate hall, wary of strangers and asking after Rahasia, so a tense casual idle keeps him present without scripting him. |

## Flagged for Neon

- Shen Matale is the only free human in the Sandral estate. His lines describe convincing
  Rahasia to escape with him, so his tense idle may want a more specific beat once the
  estate quest is staged.
- The Sandral war droids, sentry droids, and the Sandral droid are non-humanoid or scripted,
  and Nurik and Rahasia Sandral are locked by movement scripts, so they stay `do_not_touch`.