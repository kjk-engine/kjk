# Progress — `tar_m10ac` (Taris - Black Vulkar Base)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 20 |
| Active choreography assigned | 6 |
| `do_not_touch` | 14 |
| `pair_conversation` pairs formed | 2 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m10ac (20 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c16_tar10_swoopguard` | Vulkar Guard | `pair_conversation` | casual | This Vulkar guard stands facing his fellow guard, and the two chat while posted at the base. |
| `c17_tar10_swoopguard` | Vulkar Guard | `pair_conversation` | casual | This Vulkar guard stands facing his fellow guard, and the two chat while posted at the base. |
| `c18_tar10_swoopguard` | Vulkar Guard | `pair_conversation` | tense | This Vulkar guard stands facing his fellow guard, and the two confer with a tense edge. |
| `c19_tar10_swoopguard` | Vulkar Guard | `pair_conversation` | tense | This Vulkar guard stands facing his fellow guard, and the two confer with a tense edge. |
| `c09_kandonguard02` | Kandon's Bodyguard | `guard_watch` | focused | Kandon's bodyguard keeps a focused watch at his post beside the zone controller. |
| `c10_kandonguard02` | Kandon's Bodyguard | `guard_watch` | tense | Kandon's bodyguard keeps a tense watch at his post beside the zone controller. |

## Flagged for Neon

- The four Vulkar guards form two mutually facing pairs (c16↔c17 at 2.76 m and c18↔c19 at
  3.18 m), so they get `pair_conversation`. The two pairs stand about 4.5 m apart and use
  different tones (casual and tense), which keeps the cluster clear of the uniformity rule.
  Neon may prefer `guard_watch` for all four if the pairs read as incidental facing.
- Kandon's two bodyguards stand 4.8 m apart and are not facing, so they stay `guard_watch`
  rather than a pair. They are isolated from the Vulkar guards in a separate room.
- The rest of the module is Vulkar gang members, patrol droids, and junkpile droids that are
  locked scripted or non-humanoid, all left `do_not_touch`.
