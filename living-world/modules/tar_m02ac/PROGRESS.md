# Progress — `tar_m02ac` (Taris - Upper City South)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 26 |
| Active choreography assigned | 4 |
| `do_not_touch` | 22 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m02ac (26 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_zelka021` | Zelka Forn | `merchant_attend` | subdued | Zelka Forn tends her medical facility, which the Sith governor allowed her to keep open, in a quiet and timid manner. |
| `c01_gurney021` | Gurney | `merchant_attend` | casual | Gurney attends his desk post in the Upper City South and works his trade of selling rumors and news for a price. |
| `c03_kebla021` | Kebla Yurt | `merchant_attend` | casual | Kebla Yurt attends her Equipment Emporium shop and greets customers in a casual manner. |
| `c04_tar02_canttrooper` | Sith Trooper | `guard_watch` | tense | The Sith trooper stands guard outside the cantina and watches the door while he is on duty. |

## Flagged for Neon

- Gurney is not a classic shopkeeper. He sells rumors and news "for a price" from his desk
  post, so `merchant_attend` was chosen on that dealing role at moderate confidence.
- Zelka Forn runs a medical facility rather than a retail shop. `merchant_attend` treats her
  as the host of her business post.
- The 22 `do_not_touch` NPCs are mostly `LOCK:SCRIPTED` (Sith patrols, walking citizens, the
  salvage and protocol droids), plus the non-humanoid Medical Droid in Gurney's room.
