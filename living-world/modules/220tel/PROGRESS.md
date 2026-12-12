# Progress — `220tel` (Citadel Station - Suburban)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 16 |
| Active choreography assigned | 12 |
| `do_not_touch` | 4 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 220tel (16 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_sithsoldier` | Sith Commando | `guard_watch` | tense | Stands armed watch among the defense turrets. |
| `c01_sithsoldier` | Sith Commando | `guard_watch` | focused | Stands armed watch beside a blaster turret. |
| `c02_sithsoldier` | Sith Commando | `guard_watch` | subdued | Stands armed watch beside a blaster turret near a fallen body. |
| `c03_sithsoldier` | Sith Commando | `guard_watch` | casual | Stands armed watch apart from the other commandos. |
| `c04_sithsoldier` | Sith Commando | `guard_watch` | tense | Stands armed watch beside another commando. |
| `c07_tsf_lead` | TSF Officer{Leader} | `guard_watch` | focused | Stands watch over the besieged TSF position and calls for help. |
| `c08_tsf_sold` | TSF Officer{Female} | `guard_watch` | tense | Stands armed watch with the other soldiers. |
| `c09_tsf_sold` | TSF Officer{Female} | `guard_watch` | subdued | Stands armed watch with the other soldiers. |
| `c10_tsf_sold` | TSF Officer{Male} | `guard_watch` | casual | Stands armed watch with the other soldiers. |
| `c11_tsf_sold` | TSF Officer{Female} | `guard_watch` | tense | Stands armed watch with the other soldiers. |
| `c12_tsf_sold` | TSF Officer{Male} | `guard_watch` | subdued | Stands armed watch with the other soldiers. |
| `c13_tsf_sold` | TSF Officer{Male} | `guard_watch` | casual | Stands armed watch with the other soldiers. |

## Flagged for Neon

- No pairs or trios were formed. Every NPC in the room is listed as facing away from its
  neighbours, and the module is a firefight during the Sith assault, so individual guard
  watches with varied tones are the honest reading.
- Two triangles of TSF soldiers sit within 3.5 m of each other (c08/c11/c13 and
  c09/c10/c12), so trio huddles were technically possible there. They were left as
  separate watch posts because nobody faces anybody and the soldiers are under fire.
- The two heavy defense turrets and the two blaster turrets are [NON-HUMANOID] and stay
  `do_not_touch`.
- Two generic corpses lie near the Sith commandos as placeables, not NPCs, so they need no
  choreography.
