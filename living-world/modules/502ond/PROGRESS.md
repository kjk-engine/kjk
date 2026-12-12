# Progress — `502ond` (Onderon - Merchant Quarter)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 47 |
| Active choreography assigned | 22 |
| `do_not_touch` | 25 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 1 |
| Validator result | `OK 502ond (47 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c01_gelesi` | Captain Gelesi | `guard_watch` | casual | Stands armed watch among the Onderon soldiers in the market square. |
| `c02_ond_soldier` | Onderon Soldier | `guard_watch` | subdued | Stands guard near Captain Bostuco. |
| `c03_ond_soldier` | Onderon Soldier | `guard_watch` | casual | Stands guard in the market square. |
| `c04_ond_soldier` | Onderon Soldier | `guard_watch` | tense | Stands guard beside a defense turret. |
| `c05_ond_soldier` | Onderon Soldier | `guard_watch` | focused | Stands guard near the north security terminal and the large cage. |
| `c06_ond_soldier` | Onderon Soldier | `guard_watch` | subdued | Stands guard beside another soldier near a defense turret. |
| `c07_g_riiken` | Captain Riiken | `guard_watch` | tense | Stands armed watch beside his soldier and complains about the turrets. |
| `c14_gegorran` | Gegorran | `casual_idle_variety` | lively | Chats eagerly in the square about off-worlders. |
| `c15_mp_gsoldier` | Onderon Soldier{Geg} | `guard_watch` | subdued | Stands guard glaring at Gegorran. |
| `c16_mp_psoldier` | Onderon Soldier{Ponlar} | `guard_watch` | casual | Stands guard near Ponlar and the market crowd. |
| `c17_cp_replace` | Onderon Soldier{Replacement} | `guard_watch` | tense | A rattled junior officer announces the Sky Ramp closure. |
| `c18_bostuco` | Captain Bostuco | `guard_watch` | focused | Stands armed watch as the senior officer in the square. |
| `c19_ponlar` | Ponlar | `casual_idle_variety` | focused | Stands busy in the crowd and is too occupied to speak. |
| `c26_ond_soldier_ster` | Onderon Soldier{Term South} | `work_console` | focused | Works at the south security terminal 1.7 m away. |
| `c27_ond_soldier_nter` | Onderon Soldier{Term North} | `work_console` | focused | Works at the north security terminal 1.5 m away. |
| `c28_ond_soldier_ri` | Onderon Soldier{Riiken} | `guard_watch` | focused | Stands guard glaring beside Captain Riiken. |
| `c29_vaklu_troop_cs2` | Vaklu Soldier{Interrogator 2} | `trio_huddle` | tense | Huddles with two Vaklu soldiers to coordinate the interrogation. |
| `c30_vaklu_troop_cs2` | Vaklu Soldier{Interrogator 2} | `trio_huddle` | tense | Huddles with two Vaklu soldiers around the journalist. |
| `c31_vaklu_troop_cs` | Vaklu Soldier{Interrogator} | `trio_huddle` | tense | Leads the huddle that hurries the journalist out of the square. |
| `c32_journalist` | Iziz Citizen{Journalist} | `casual_idle_variety` | tense | Protests among the Vaklu soldiers that he is not a spy. |
| `c33_al_twilek` | {Alien Politics}Twi'lek | `pair_conversation` | tense | Holds a pointed political conversation with the facing Devaronian. |
| `c34_al_gran` | {Alien Politics}Devaronian | `pair_conversation` | tense | Holds a political conversation with the facing Twi'lek. |

## Flagged for Neon

- Captain Gelesi is an armed captain standing among the soldiers, so he gets a guard watch
  rather than a merchant post. He runs no business stand in the sheet.
- In the interrogation scene the Vaklu soldier c29 faces both the lead interrogator and the
  journalist, but an assignment allows only one partner. The three Vaklu soldiers huddle
  together instead, and the journalist stands apart as the subject of their attention.
- The two soldiers who only glare at the player (c15 and c28) keep guard watches with quiet
  tones. Their glare is left to the engine.
- Ponlar is marked too busy to speak and has no notable prop within 3.5 m, so he gets the
  idle default with a focused tone.
- The large cage near the north terminal is a placeable with no occupant NPC, so nothing
  choreographs it.
