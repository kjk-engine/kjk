# Progress — `stunt_44` (M12aa)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 2 |
| Active choreography assigned | 2 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_44 (2 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_yoda` | Vandar | `casual_idle_variety` | `subdued` | A hologram figure standing beside Dodonna in this cutscene module. |
| `c01_dodonna` | Dodonna | `casual_idle_variety` | `focused` | A hologram figure standing beside Vandar in this cutscene module. |

## Flagged for Neon

- Both figures use hologram body models (`c_holovandar`, `c_holododonna`) inside a stunt and
  cutscene module. I gave them casual idle variety so they stay present without disturbing
  the forward-facing tableau. If the cutscene or the native hologram animation owns their
  pose, `do_not_touch` may be the better call.
- The two stand 0.55 m apart but face the same direction as a side-by-side tableau, so I did
  not pair them. If they are meant to confer, a pair would turn them toward each other.