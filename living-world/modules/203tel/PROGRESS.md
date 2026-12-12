# Progress — `203tel` (Citadel Station - Residential 082 East)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 20 |
| Active choreography assigned | 10 |
| `do_not_touch` | 10 |
| `pair_conversation` pairs formed | 2 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 203tel (20 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c07_telm02s` | Telosian{M02s} | `pair_conversation` | casual | Trades gossip with the facing Telosian woman about Czerka's mercenaries. |
| `c08_telf02s` | Telosian{F02s} | `pair_conversation` | casual | Trades gossip with the facing Telosian man about the war and Czerka's jobs. |
| `c13_telf01s` | Telosian{F01s} | `pair_conversation` | subdued | Holds a quiet conversation with the facing resident about the war's effect on prices. |
| `c14_telm02s` | Telosian{M02s} | `pair_conversation` | subdued | Holds a quiet conversation with the facing resident about the crime syndicate inside Czerka's operation. |
| `c18_harra` | Harra | `sit_relax` | casual | Sits in the luxurious chair of her office during her off-duty hours. |
| `c05_203_lorso` | Jana Lorso | `work_console` | focused | Works at the computer panel on her desk as the Czerka executive running her office. |
| `c06_203_thugd1` | Exchange Thug{door1} | `guard_watch` | tense | Stands guard at the door of the Bumani Exchange Corp. and shoves at passers-by. |
| `c00_203_tsf2` | TSF Officer{2} | `guard_watch` | subdued | Stands armed watch inside the assigned quarters. |
| `c01_203_tsf1` | TSF Officer{1} | `guard_watch` | casual | Stands armed watch beside the cots in the assigned quarters. |
| `c02_203_gren` | Lieutenant Grenn | `guard_watch` | focused | Stands watch over the assigned quarters as the Republic officer in charge of the house arrest. |

## Flagged for Neon

- Harra's `sit_relax` is a judgment call. She is a Czerka employee in her office, and her
  dialogue says these are her off-duty hours, so sitting in the office chair at 1.1 m fits.
  Confidence is set to 0.65.
- B-4D4, Jana Lorso's assistant droid, is [NON-HUMANOID] and mobile, so it stays
  `do_not_touch` rather than earning the stationary-character exception.
- The three officers in room 203tely stand watch separately with three distinct tones. No
  trio huddle was formed because the sheet lists them all as facing away from each other.
- The two Telosian pairs reuse the same resident dialogue lines, which reads as duplicate
  filler talk in the original module.
