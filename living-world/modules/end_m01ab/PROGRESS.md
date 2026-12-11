# Progress — `end_m01ab` (Endar Spire - Starboard Section)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 10 |
| Active choreography assigned | 3 |
| `do_not_touch` | 7 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK end_m01ab (10 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| c00_carth | Carth | guard_watch | focused | Carth, a Republic officer, keeps watch over the deck while warning the player about the Sith squad on the far side. |
| c08_end_sithsol01 | Sith Soldier | guard_watch | tense | An armed Sith soldier stands watch in the starboard section corridor during the boarding. |
| c09_end_sithsol01 | Sith Soldier | guard_watch | focused | An armed Sith soldier keeps watch near the Republic soldier he cut down during the boarding. |

## Flagged for Neon

- The combat droid c06_end_assaultdroid is non-humanoid, so it stays do_not_touch and keeps its engine behavior.
- The Sith troopers in room m01ab_11a and c07_end_sith03 are scripted, so the filler left them do_not_touch.
- The Sith soldier c09_end_sithsol01 stands near a Republic soldier corpse. inspect_prop on the corpse was considered, but guard_watch was chosen because he is an armed soldier on watch.
