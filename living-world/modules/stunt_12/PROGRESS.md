# Progress — `stunt_12` (Untitled)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 16 |
| Active choreography assigned | 5 |
| `do_not_touch` | 11 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK stunt_12 (16 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_stunt12_saul` | Admiral Saul Karath | `casual_idle_variety` | focused | Admiral Saul Karath stands his post alone on the bridge and keeps his attention on his duties. |
| `c02_stunt12_officer1` | Sith Lieutenant | `pair_conversation` | focused | A Sith lieutenant listens to a soldier's report while the two stand face to face on the bridge. |
| `c03_stunt12_soldier1` | Sith Soldier | `pair_conversation` | tense | A Sith soldier reports to the lieutenant while the two stand face to face on the bridge. |
| `c14_stunt12_sith` | Sith Captain | `guard_watch` | focused | A Sith captain stands posted on the bridge beside his fellow captain. |
| `c15_stunt12_sith2` | Sith Captain | `guard_watch` | tense | The second Sith captain keeps watch on the bridge near the information terminal. |

## Flagged for Neon

- The module carries no dialogue samples at all, so every reading comes from placement and
  role alone. The lieutenant-and-soldier pair was paired because they stand face to face at
  1.7 m, the only mutually facing pair in the module. Worth a visual check.
- The second Sith captain stands 3.3 m from the information terminal, just inside the
  `inspect_prop` range, but he and the first captain were both kept on `guard_watch` because
  they read as a posted pair rather than a terminal user.
