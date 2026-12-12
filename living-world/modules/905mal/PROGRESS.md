# Progress — `905mal` (Malachor V - Trayus Crescent)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 34 |
| Active choreography assigned | 34 |
| `do_not_touch` | 0 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 905mal (34 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_sithassassin` | Sith Assassin | `guard_watch` | tense | A Sith Assassin stands watch over the Trayus Crescent. |
| `c01_sithassassin` | Sith Assassin | `guard_watch` | focused | A Sith Assassin keeps watch beside its fellow assassin. |
| `c02_sithassassin` | Sith Assassin | `guard_watch` | subdued | A Sith Assassin stands watch over the Trayus Crescent. |
| `c03_sithsoldier` | Sith Commando | `guard_watch` | casual | A Sith Commando stands watch over the Trayus Crescent. |
| `c04_sithsoldier` | Sith Commando | `guard_watch` | tense | A Sith Commando keeps watch over the crescent's approaches. |
| `c05_darkjedi` | Dark Jedi{Male 2} | `guard_watch` | focused | A Dark Jedi stands watch beside two apprentices. |
| `c06_darkjedi` | Dark Jedi Apprentice{Female 2} | `guard_watch` | subdued | A Dark Jedi Apprentice stands watch beside the Dark Jedi. |
| `c07_darkjedi` | Dark Jedi Apprentice{Male 2} | `guard_watch` | tense | A Dark Jedi Apprentice stands watch beside the Dark Jedi. |
| `c08_g_darkjedi04` | Sith Marauder | `guard_watch` | tense | A Sith Marauder stands watch over the Trayus Crescent. |
| `c09_sithassassin` | Sith Assassin | `guard_watch` | tense | A Sith Assassin stands watch over the Trayus Crescent. |
| `c10_sithassassin` | Sith Assassin | `guard_watch` | focused | A Sith Assassin keeps watch beside its fellows. |
| `c11_sithassassin` | Sith Assassin | `guard_watch` | subdued | A Sith Assassin keeps watch beside its fellows. |
| `c12_sithassassin` | Sith Assassin | `guard_watch` | casual | A Sith Assassin stands watch at the edge of the crescent. |
| `c13_sithassassin` | Sith Assassin | `guard_watch` | tense | A Sith Assassin stands watch over the Trayus Crescent. |
| `c14_sithassassin` | Sith Assassin | `guard_watch` | focused | A Sith Assassin keeps watch beside its fellow assassin. |
| `c15_sithsoldier` | Sith Commando | `guard_watch` | focused | A Sith Commando stands watch over the Trayus Crescent. |
| `c16_sithsoldier` | Sith Commando | `guard_watch` | tense | A Sith Commando keeps watch beside its fellow commando. |
| `c17_sithsoldier` | Sith Commando | `guard_watch` | subdued | A Sith Commando stands watch over the Trayus Crescent. |
| `c18_sithsoldier` | Sith Commando | `guard_watch` | focused | A Sith Commando keeps watch beside its fellow commando. |
| `c19_darkjedi` | Dark Jedi{Female 2} | `guard_watch` | casual | A Dark Jedi stands watch beside her apprentice. |
| `c20_darkjedi` | Dark Jedi Apprentice{Female 2} | `guard_watch` | subdued | A Dark Jedi Apprentice stands watch beside the Dark Jedi. |
| `c21_g_darkjedi04` | Sith Lord | `guard_watch` | tense | A Sith Lord stands watch over two apprentices. |
| `c22_sithappren` | Sith Apprentice | `guard_watch` | focused | A Sith Apprentice stands watch beside the Sith Lord. |
| `c23_sithappren` | Sith Apprentice | `guard_watch` | subdued | A Sith Apprentice stands watch near the Sith Lord. |
| `c24_g_darkjedi04` | Sith Marauder | `guard_watch` | casual | A Sith Marauder stands watch over the Trayus Crescent. |
| `c25_sithsoldier` | Sith Commando | `guard_watch` | tense | A Sith Commando stands watch over the Trayus Crescent. |
| `c26_sithsoldier` | Sith Commando | `guard_watch` | focused | A Sith Commando keeps watch among the Sith posted at the crescent. |
| `c27_sithsoldier` | Sith Commando | `guard_watch` | subdued | A Sith Commando keeps watch among the Sith posted at the crescent. |
| `c28_sithappren` | Sith Apprentice | `guard_watch` | tense | A Sith Apprentice stands watch among the Sith posted at the crescent. |
| `c29_sithassassin` | Sith Assassin | `guard_watch` | focused | A Sith Assassin stands watch among the Sith posted at the crescent. |
| `c30_sithassassin` | Sith Assassin | `guard_watch` | subdued | A Sith Assassin stands watch among the Sith posted at the crescent. |
| `c31_sithassassin` | Sith Assassin | `guard_watch` | casual | A Sith Assassin stands watch among the Sith posted at the crescent. |
| `c32_g_darkjedi04` | Sith Lord | `guard_watch` | tense | A Sith Lord stands watch over the Trayus Crescent. |
| `c33_g_darkjedi04` | Sith Marauder{Female} | `guard_watch` | focused | A Sith Marauder stands watch beside the Sith Lord. |

## Flagged for Neon

- Every one of the 34 NPCs is an armed humanoid Sith or Dark Jedi (Commandos, Assassins, Apprentices, Lords, Marauders, and Dark Jedi) with no dialogue and no props within reach, so all are active and all got `guard_watch`. This is a pure posted-Sith combat module.
- The brief steers Malachor's Trayus modules toward guard watches and varied tones over forcing pairs, so no pairs or trios were formed even though a few assassins and commandos stand mutually facing in the dense clusters.
- Tones are spread across tense, focused, subdued, and casual so that no five-metre neighbourhood holds three or more of the same tone, which keeps the crowd-uniformity warning clear across the five room clusters.
