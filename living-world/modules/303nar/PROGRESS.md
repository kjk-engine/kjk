# Progress — `303nar` (Nar Shaddaa - Docks)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 35 |
| Active choreography assigned | 15 |
| `do_not_touch` | 20 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 2 |
| Validator result | `OK 303nar (35 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c02_fassa` | {kds}Fassa | `merchant_attend` | focused | Fassa attends the docking fee post and collects fees from arriving ships while managing a heavy workload. |
| `c06_voggathug1` | {MHC}Vogga's Thug | `guard_watch` | tense | Vogga's thug stands watch at the Hutt's chambers and demands each visitor state their business. |
| `c16_sullustan_vogga` | {MHC}Bith{Outside Vogga} | `casual_idle_variety` | casual | The Bith outside Vogga's chambers gossips with visitors about how Vogga runs Nar Shaddaa. |
| `c17_twilek_servant` | {MHC}Twi'lek Servant | `merchant_attend` | focused | The Twi'lek servant attends Vogga's household and guides guests to see her resting master. |
| `c29_tran_jekk` | {MHC}Trandoshan{Brown} | `guard_watch` | tense | The Trandoshan stands watch at the Jekk'Jekk Tarr entrance and keeps humans out of the poisonous bar. |
| `c30_rod_jekk` | {MHC}Gran | `guard_watch` | focused | The Gran stands watch at the Jekk'Jekk Tarr entrance and warns humans to stay out. |
| `c31_mand_lead` | {MHC}Mandalorian{Leader} | `trio_huddle` | subdued | The Mandalorian leader huddles with two clan members to discuss the clan's search for work on Nar Shaddaa. |
| `c32_mandalorian` | {MHC}Mandalorian | `trio_huddle` | focused | The Mandalorian huddles with the clan leader and another member while the clan looks for work. |
| `c33_mandalorian` | {MHC}Mandalorian | `trio_huddle` | focused | The Mandalorian huddles with the clan leader and another member while the clan looks for work. |
| `c08_redeclipsecrew1` | {kds}Lunar Shadow Crewman | `trio_huddle` | casual | The Lunar Shadow crewman huddles with two fellow crewmen to thank the stranger and ask after their captain. |
| `c09_redeclipsecrew2` | {kds}Lunar Shadow Crewman{2} | `trio_huddle` | lively | The Lunar Shadow crewman huddles with two fellow crewmen to thank the stranger and ask after their captain. |
| `c10_redeclipsecrew3` | {kds}Lunar Shadow Crewman{3} | `trio_huddle` | casual | The Lunar Shadow crewman huddles with two fellow crewmen to thank the stranger and ask after their captain. |
| `c11_lootra` | {kds}Lootra | `casual_idle_variety` | lively | Lootra the smuggler lingers at the docks, hopeful after being reunited with his wife. |
| `c12_voggathief1` | {CA}Aqualish Thug{Thief 1} | `pair_conversation` | tense | The Aqualish thief conspires face to face with a Gran thief about finding a way into Vogga's chambers. |
| `c13_voggathief2` | {CA}Gran Thug{Thief2} | `pair_conversation` | tense | The Gran thief conspires face to face with an Aqualish thief about finding a way into Vogga's chambers. |

## Flagged for Neon

- The two Jekk'Jekk Tarr doormen (`c29_tran_jekk` and `c30_rod_jekk`) stand 3.68 m apart,
  just over the 3.5 m pair limit, so they were left as separate guard watches with different
  tones instead of a pair.
- Fassa and the Twi'lek servant were given `merchant_attend` as attendants at a business post
  (the docking fee post and Vogga's household respectively); neither is a shopkeeper in the
  strict sense, so this is a judgment call.
- Lasavvou (`c07_lasavvou`) is a named non-humanoid Ithorian with dialogue disputing a
  departure fee, but he is a passenger rather than a shopkeeper, organizer, or host, so he was
  left `do_not_touch`.
- All twenty `do_not_touch` entries are droids, protocol droids, kath hounds, the scripted
  Bith scientist, and Vogga himself. No corpses among the eligible NPCs.
