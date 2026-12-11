# Progress — `manm26ac` (Manaan - West Central)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 25 |
| Active choreography assigned | 3 |
| `do_not_touch` | 22 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK manm26ac (25 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c03_man26_travel` | Traveler | `casual_idle_variety` | lively | The traveler gossips about the kolto clampdown and the Sith revolt in the West Central plaza, so a lively idle suits his chatty manner. |
| `c24_man26_travel` | Traveler | `casual_idle_variety` | subdued | A second traveler repeats the same market gossip from a different corner of the district, so a quieter subdued idle keeps the two distinct. |
| `c21_man26_jolan` | Jolan Aphett | `cantina_patron` | focused | Jolan Aphett is absorbed in a losing Pazaak match and laments his losses, so a focused patron idle fits his concentration on the game. |

The other 22 NPCs are Selkath (non-humanoid), soldiers locked by script, or droids, so they
stay `do_not_touch`. Neither traveler can form a pair: their nearby conversational partners
are Selkath, which are non-humanoid and cannot take the pair preset.

## Flagged for Neon

- Jolan Aphett stands 1.4 m from a bench, so `sit_relax` was an option. I chose
  `cantina_patron` to match the traveling Pazaak player precedent (Sol'aa in `danm13`).
  Neon can confirm the standing patron pose reads better than a seated one.
