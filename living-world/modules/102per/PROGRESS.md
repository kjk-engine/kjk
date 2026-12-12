# Progress — `102per` (Peragus - Mining Tunnels)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 38 |
| Active choreography assigned | 1 |
| `do_not_touch` | 37 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 102per (38 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c33_atton` | Atton{Temp} | `guard_watch` | `focused` | Atton fights alongside the Exile against the mining droids, so he holds a focused, combat-ready watch instead of idle chatter. |

## Flagged for Neon

- This module is almost entirely non-humanoid. All 36 mining, excavator, and maintenance
  droids carry the `[NON-HUMANOID]` tag, and one damaged mining droid (`c10_tdroid`) is
  `[LOCK:SCRIPTED]`, so all 37 stay `do_not_touch` and only Atton is active.
- Atton{Temp} is the placeholder version of Atton used during the Peragus escape, and his
  dialogue shows him mid-combat ("too focused on the enemies to speak to you right now").
  I gave him `guard_watch` with a `focused` tone as the closest combat-ready stance. If the
  engine's escape combat script owns him at runtime, this assignment is cosmetic only.