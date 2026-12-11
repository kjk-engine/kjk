# Progress — `tar_m03af` (Taris - Swoop Platform)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 8 |
| Active choreography assigned | 7 |
| `do_not_touch` | 1 |
| `pair_conversation` pairs formed | 2 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m03af (8 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_tar03_mechanic` | Mechanic | `casual_idle_variety` | casual | The Ithorian mechanic tends his swoop bike at the platform and sends riders off to the race announcer. |
| `c01_tar03_doba` | Doba | `pair_conversation` | lively | Doba and Redros, two swoop riders, stand face to face and compare notes on the rookie's run. |
| `c02_anglu` | Anglu | `pair_conversation` | casual | Anglu and Phirk, two veteran riders, stand face to face and trade dry remarks about first-year racers. |
| `c03_tar03_phirk` | Phirk | `pair_conversation` | tense | Phirk warns the rookie about the track's dangers while he and Anglu stand face to face. |
| `c04_redros` | Redros | `pair_conversation` | casual | Redros mocks the rookie's run while he and Doba stand face to face on the platform. |
| `c05_raceannoun031` | Race Announcer | `merchant_attend` | lively | The race announcer hosts the swoop platform's business post, checks sponsors, and sends riders to the track. |
| `c07_tar03_bastguard` | Vulkar Guard | `guard_watch` | focused | The Vulkar Guard stands armed beside the holding cage and keeps visitors away from the prisoner. |

## Flagged for Neon

- The Mechanic is tagged [NON-HUMANOID] (an Ithorian), but he is the prominent stationary
  worker of the swoop platform, so he was given `casual_idle_variety` under the brief's
  shopkeeper/organizer exception. Worth a second look in the vision pass.
- The four riders address the rookie in their dialogue, yet each two stands face to face with
  the other at 1.4–2.3 m, so both pairs were staged as `pair_conversation`. The two pairs sit
  8 m apart, which keeps the crowd-uniformity rule clear.
- The Race Announcer stands at his announcer desk (0.4 m) and hosts the racing post, so he got
  `merchant_attend` as a business host rather than a plain idle.
