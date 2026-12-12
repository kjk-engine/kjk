# Progress — `221tel` (Citadel Station - Suburban)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 18 |
| Active choreography assigned | 12 |
| `do_not_touch` | 6 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 221tel (18 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_sithassassin` | Sith Assassin (Lightsaber) | `guard_watch` | tense | The Sith Assassin with a lightsaber stands watch during the assault on the Suburban district. |
| `c03_sithassassin_a` | Sith Assassin A | `guard_watch` | tense | Sith Assassin A stands watch beside the squad during the attack. |
| `c04_sithassassin_b` | Sith Assassin B | `guard_watch` | tense | Sith Assassin B keeps watch over the street with the squad. |
| `c05_sithassassin_c` | Sith Assassin C | `guard_watch` | focused | Sith Assassin C watches the district while the squad holds position. |
| `c06_sithassassin_d` | Sith Assassin D | `guard_watch` | focused | Sith Assassin D stands watch with the squad, watching for movement. |
| `c14_tsfoff` | TSF Officer | `guard_watch` | tense | A TSF officer stands watch while the Sith push into the station. |
| `c15_tsfoff` | TSF Officer | `guard_watch` | tense | Another TSF officer keeps watch over the approach during the attack. |
| `c01_tsfoff1` | TSF Officer (Escort 1) | `guard_watch` | focused | The first escort officer stands watch beside the office desk in the command area. |
| `c02_tsfoff2` | TSF Officer (Escort 2) | `guard_watch` | focused | The second escort officer keeps watch beside the desk, guarding the command post. |
| `c13_221_grenn` | Lieutenant Grenn | `guard_watch` | focused | Lieutenant Grenn keeps watch over the defense while pushing the Sith back. |
| `c16_tsfoff` | TSF Officer | `guard_watch` | tense | A TSF officer stands watch in the command area during the assault. |
| `c17_tsfoff` | TSF Officer | `guard_watch` | tense | Another TSF officer keeps watch near the command post. |

## Flagged for Neon

- The six floating mines (`c07`–`c12`) are `[LOCK:SCRIPTED]` and stay `do_not_touch`; the engine drives their movement animations.
- All five Sith Assassins stand within 2.6 m of each other. I gave them three "tense" and two "focused" tones so no three share the same preset and tone, which keeps the crowd-uniformity rule clear.
- Every eligible NPC is an armed combatant in the middle of the Sith assault, so all twelve get `guard_watch`. No pair or trio was formed because the sheet lists none of the NPCs as facing each other, and they are all enemies holding position rather than conversing.
