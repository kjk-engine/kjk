# Progress — `302nar` (Nar Shaddaa - Refugee Quad)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 67 |
| Active choreography assigned | 19 |
| `do_not_touch` | 48 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 302nar (67 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c24_overseer` | Saquesh | `merchant_attend` | lively | The Overseer attends his business post after arranging the refugee deal and Nadaa's sale to him. |
| `c55_personal_guard1` | Saquesh Personal Guard{1} | `guard_watch` | tense | Stands armed watch near the Overseer's quarters and sizes up every stranger. |
| `c56_personal_guard2` | Saquesh Personal Guard{2} | `guard_watch` | tense | Stands armed watch at the far end of the Overseer's quarters. |
| `c52_serrocothug1` | Serroco Thug | `guard_watch` | tense | Stands watch over the eastern Serroco territory and threatens strangers. |
| `c66_adana` | Adana | `casual_idle_variety` | casual | The young woman saved from Saquesh's hounds idles in the alley and greets returning strangers. |
| `c27_veteranm` | Kaul | `merchant_attend` | casual | Tends his post selling information to strangers for twenty credits. |
| `c01_kahranna` | Kahranna | `casual_idle_variety` | subdued | Idles among the refugees and waits for word of a pilot to carry them away. |
| `c03_odis` | Odis | `casual_idle_variety` | tense | The smuggler idles impatiently and presses strangers for luck at the docks. |
| `c05_serrocothug1` | Serroco Thug | `guard_watch` | tense | Stands watch over the southern quarter and tells strangers to get out. |
| `c57_refugeem` | Refugee{Man02} | `casual_idle_variety` | subdued | Idles in despair and says the refugees have nothing left to give or steal. |
| `c41_serrocoleader` | Serroco Leader | `guard_watch` | tense | Stands watch over the stronghold and barks at strangers to get out. |
| `c48_serrocothugveteran` | Serroco Veteran | `guard_watch` | tense | Stands armed watch at the stronghold's edge and vows to cut down more refugees. |
| `c49_serrocothugveteran` | Serroco Veteran | `guard_watch` | tense | Stands armed watch beside the leader and keeps the gang's ground. |
| `c50_serrocothugveteran` | Serroco Veteran | `guard_watch` | subdued | Stands armed watch and mutters that the gang must stick together. |
| `c51_serrocothugveteran` | Serroco Veteran | `guard_watch` | subdued | Stands armed watch near the leader and guards the gang's ground. |
| `c02_nadaa` | Nadaa | `casual_idle_variety` | subdued | Idles among the refugees and worries whether Saquesh's men took her daughter. |
| `c26_hussef` | Hussef | `casual_idle_variety` | focused | The refugee spokesman idles while looking out for the others and plans to speak with the Overseer. |
| `c47_aaida` | Aaida | `casual_idle_variety` | subdued | Idles among the refugees and mourns her husband Lootra lost in the war. |
| `c64_refugeem` | Refugee{Man02} | `casual_idle_variety` | subdued | Idles in despair and says there is nothing left to steal. |

The 48 `do_not_touch` NPCs are the scripted Exchange thug patrols (c06–c23, c25), the
scripted Serroco thug patrols (c29–c40, c42, c43, c53, c54), the scripted refugees and
veterans (c04, c28, c44, c45, c46, c58–c62, c65), the scripted Geriel (c00), and the
non-humanoid Exchange thug (c63).

## Flagged for Neon

- Saquesh's `merchant_attend` is a judgment call. He is an armed Quarren slaver boss, but his
  role is the Overseer who runs the refugee deal and bought Nadaa, so he attends a business
  post rather than standing guard. Confidence is set to 0.7.
- Kaul's `merchant_attend` is a judgment call. He is an information broker selling gossip for
  twenty credits, which reads as a vendor post rather than a shop. Confidence is set to 0.7.
- No pairs or trios were formed. No two eligible NPCs are mutually facing within 3.5 m: the
  Serroco veterans stand in a ring facing outward, the Saquesh guards stand 8–17 m apart, and
  the refugees are scattered across the quad.
- The Serroco cluster (leader plus four veterans) uses three `tense` and two `subdued` tones so
  that no four of them share one preset and tone within 5 m. The largest shared group is two.
