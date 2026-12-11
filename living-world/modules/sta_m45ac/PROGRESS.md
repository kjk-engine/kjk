# Progress — `sta_m45ac` (Star Forge - Command Center)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 11 |
| Active choreography assigned | 3 |
| `do_not_touch` | 8 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK sta_m45ac (11 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_sta45c_malak` | Darth Malak | `guard_watch` | tense | The Dark Lord commands the Star Forge command center with a tense, imposing watch. |
| `c01_sta_45darthmalak` | Darth Malak | `guard_watch` | tense | Darth Malak presides over the command center where the Jedi visionary confronts him. |
| `c02_sta_jedivic1` | Jedi Knight | `meditate` | subdued | The Jedi visionary keeps a contemplative, subdued presence beside Darth Malak. |

## Flagged for Neon

- Both Darth Malak instances are final-boss characters with no dialogue sample, so they get
  `guard_watch` as the closest imposing-presence preset rather than a crowd idle. They sit
  in separate rooms far apart, so the shared preset causes no crowd-uniformity warning.
- The Jedi Knight (`c02`, a "visionary") stands 1.4 m from Darth Malak in a standoff but is
  not listed as facing him, so no `pair_conversation` was formed. `meditate` was chosen as
  the contemplative Jedi preset; confidence is lower because the Star Forge is not a quiet
  setting.