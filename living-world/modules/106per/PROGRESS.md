# Progress — `106per` (Peragus - Hangar Bay)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 23 |
| Active choreography assigned | 1 |
| `do_not_touch` | 22 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 106per (23 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c08_3cfdbroke` | 3CFD{Broken} | `casual_idle_variety` | `subdued` | The damaged utility droid 3CFD sits in the hangar as a prominent stationary figure, so it holds a subdued idle rather than a combat or scripted routine. |

## Flagged for Neon

- 3CFD{Broken} is the only eligible NPC, and its single dialogue line is an inspection note
  ("this utility droid looks as if it has suffered irreparable damage"). The scene dump
  still marks it humanoid (a T3-M4 body), so I gave it a subdued `casual_idle_variety` as a
  prominent stationary figure. If the engine treats it as a wreck rather than a character,
  Neon should switch it to `do_not_touch`.
- The other 22 NPCs are locked: 16 mining, excavator, and environment droids are
  `[NON-HUMANOID]`, and 6 Mining Droid Mark II units are `[LOCK:SCRIPTED]` (they move toward
  the player). All stay `do_not_touch`.