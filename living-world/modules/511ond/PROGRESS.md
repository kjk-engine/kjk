# Progress — `511ond` (Merchant Quarter)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 6 |
| Active choreography assigned | 3 |
| `do_not_touch` | 3 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 1 |
| Validator result | `OK 511ond (6 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c03_kavar` | Master Kavar | `trio_huddle` | focused | Master Kavar huddles with Captain Kadron and Queen Talia to confer. |
| `c04_kadron` | Captain Kadron | `trio_huddle` | tense | Captain Kadron huddles with Master Kavar and Queen Talia to confer. |
| `c05_talia` | Queen Talia | `trio_huddle` | subdued | Queen Talia huddles with Master Kavar and Captain Kadron to confer. |

## Flagged for Neon

- Three Dead Soldiers (`c00_dead_soldier`, `c01_dead_soldier`, `c02_dead_soldier`) are [ELIGIBLE] humanoid bodies with no dialogue, so they stay `do_not_touch` as corpses and are flagged here exactly as in Batch 2.
- Master Kavar is mutually facing both Captain Kadron (2.33 metres) and Queen Talia (2.54 metres), while Kadron and Talia face away from each other. The three still stand within 1.97 to 2.54 metres of each other, so they form the module's one trio rather than a pair, with Kavar as the hub of the huddle.
- Queen Talia carries the only dialogue in the module ("Colonel Tobin has ordered us to follow you"), with irony and stubborn bitterness, so she gets the subdued tone while the Captain takes tense and Kavar takes focused.
