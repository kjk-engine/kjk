# Progress — `manm26ae` (Manaan - East Central)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 31 |
| Active choreography assigned | 8 |
| `do_not_touch` | 23 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK manm26ae (31 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c04_man26_repint` | Intelligence Officer | `pair_conversation` | `focused` | The officer works the interrogation and questions the caged prisoner. |
| `c07_man26_repsol1` | Republic Soldier | `guard_watch` | `focused` | On duty at the kolto office, referring citizens to the diplomatic corps. |
| `c08_man26_repsol1` | Republic Soldier | `guard_watch` | `focused` | Stands on duty in the same office hall. |
| `c12_man26_repamb` | Republic Soldier | `casual_idle_variety` | `casual` | Off-duty soldier commenting on kolto production and the silent Sith Embassy. |
| `c17_man26_sithpris` | Sith Prisoner | `pair_conversation` | `subdued` | The caged prisoner groans wearily while the officer questions him. |
| `c21_man26_tyvark` | Tyvark Luowan | `merchant_attend` | `lively` | Runs a store and welcomes customers with news of the galaxy. |
| `c29_man28_shady` | Shady Rodian | `merchant_attend` | `subdued` | Waits at his known spot for those who wish to do business. |
| `c30_duros` | Hulas | `merchant_attend` | `casual` | Attends his post as a contact for the Genoharadan. |

## Flagged for Neon

- The officer and prisoner pair stand 2.02 m apart but are placed not facing each other. The
  director tracks partner gaze, so the pair idle should orient them into the interrogation.
- Hulas's role is unclear. He is a contact for the Genoharadan, a guild that belongs to
  KOTOR 2, and his lines read as a fixer rather than a shopkeeper. I treated him as a casual
  merchant attend; Neon may prefer `casual_idle_variety` for him.
- The Shady Rodian uses the `man28_shady` asset inside this module. He is a discreet dealer,
  so he gets a subdued merchant attend rather than a welcoming one.
- The two on-duty Republic soldiers stand 5.7 m apart, outside the 5 m crowd radius, so both
  keep the same focused guard watch without a uniformity warning.