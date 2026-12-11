# Progress — `tat_m17aa` (Tatooine - Anchorhead)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 41 |
| Active choreography assigned | 25 |
| `do_not_touch` | 16 |
| `pair_conversation` pairs formed | 6 |
| `trio_huddle` trios formed | 1 |
| Validator result | `OK tat_m17aa (41 assignments, 0 warnings)` |

### Active assignments

The town is dense with facing pairs, so most active NPCs pair up. Six reciprocal pairs and
one trio cover 15 NPCs; the remaining 10 are solo posts and idles.

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c03_tat17_12rodia_01` | Duros Miner | `pair_conversation` | casual | Compares mining shifts and kolto prices with the tradesman 1.3 m away. |
| `c30_tat17_news_01` | Anchorhead Tradesman | `pair_conversation` | casual | Reciprocal partner; shares kolto news face to face. |
| `c31_tat17_news_01` | Anchorhead Tradesman | `pair_conversation` | subdued | Downbeat about the scarce shifts with the miner 1.2 m away. |
| `c36_tat17_12rodia_01` | Duros Miner | `pair_conversation` | subdued | Reciprocal partner; laments the shrinking mines. |
| `c25_tat17_news_01` | Anchorhead Tradesman | `pair_conversation` | casual | Trades export news with the miner 1.4 m away. |
| `c37_tat17_12rodia_03` | Duros Miner | `pair_conversation` | casual | Reciprocal partner. |
| `c04_tat17_12trade_01` | Czerka Trade Officer | `pair_conversation` | tense | Brushes off the tradesman 1.1 m away, calling him ship-rat rabble. |
| `c26_tat17_news_01` | Anchorhead Tradesman | `pair_conversation` | tense | Reciprocal partner; keeps talking despite being brushed off. |
| `c32_tat17_12comm_01` | Citizen of Anchorhead | `pair_conversation` | subdued | Talks with the weary miner 0.9 m away about his wiped-out farm. |
| `c39_tat17_12rodia_01` | Duros Miner | `pair_conversation` | subdued | Reciprocal partner; both discouraged. |
| `c10_tat17_12trade_03` | Czerka Trade Officer | `pair_conversation` | casual | Deals with the tradesman 2.0 m away about trade floor business. |
| `c28_tat17_news_01` | Anchorhead Tradesman | `pair_conversation` | casual | Reciprocal partner; asks about the kolto restrictions. |
| `c09_tat17_12trade_02` | Czerka Trade Officer | `trio_huddle` | tense | Leads the grumbling huddle with the citizen and the miner. |
| `c35_tat17_12comm_01` | Citizen of Anchorhead | `trio_huddle` | tense | Airds what Czerka did to his farm in the huddle. |
| `c38_tat17_12rodia_04` | Duros Miner | `trio_huddle` | tense | Reciprocal member; all three complain about the colony's luck. |
| `c00_tat17_03shari_01` | Sharina Fizark | `injured_or_exhausted` | subdued | Begs for help with nothing left and her children hungry. |
| `c29_tat17_news_07` | Anchorhead Tradesman | `merchant_attend` | casual | Works his corner of the trade floor spreading kolto news. |
| `c27_tat17_news_06` | Anchorhead Tradesman | `merchant_attend` | casual | Tends his spot among the droids and Jawas. |
| `c06_tat17_12trade_01` | Czerka Trade Officer | `merchant_attend` | focused | Has business to attend to and shooes away every citizen. |
| `c34_tat17_12comm_01` | Citizen of Anchorhead | `casual_idle_variety` | tense | Grumbles that Czerka did nothing after the Sand People. |
| `c14_tat17_12comm_07` | Citizen of Anchorhead | `casual_idle_variety` | subdued | Stands quietly near the Dark Jedi patrol, worn out. |
| `c07_tat17_12rodia_03` | Duros Miner | `casual_idle_variety` | casual | Stands between shifts with no work available. |
| `c33_tat17_12comm_01` | Citizen of Anchorhead | `casual_idle_variety` | subdued | Weighs giving up digging beside the miner. |
| `c08_tat17_12rodia_04` | Duros Miner | `casual_idle_variety` | subdued | Stands alone with hardly any shifts left. |
| `c02_tat17_11guard_01` | Gate Guard Billan | `guard_watch` | tense | Checks Czerka authorization at the town gate. |

The 16 `do_not_touch` NPCs are Jawas, utility droids, Iziz, the Ronto, and Dark Jedi or
mechanics locked by script.

## Flagged for Neon

- Fifteen of the 25 active NPCs form pairs or the trio. The staging mirrors the town's
  facing placement, but Neon should confirm the crowd does not read as "everyone chatting"
  once screenshots exist.
- Sharina Fizark is a beggar, not an injured character. `injured_or_exhausted` was the
  closest preset for her weary desperation; Neon can confirm the pose reads correctly.
- Miner, tradesman, and citizen dialogue is templated (identical lines across NPCs). Tones
  vary across the pairs, but Neon should watch for cloned poses among the same-template
  crowd.
