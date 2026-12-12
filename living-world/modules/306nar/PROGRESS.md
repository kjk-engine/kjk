# Progress — `306nar` (Nar Shaddaa - Entertainment Promenade)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 28 |
| Active choreography assigned | 14 |
| `do_not_touch` | 14 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 1 |
| Validator result | `OK 306nar (28 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c10_drunk` | {CA}Duros Thug{Drunk} | `casual_idle_variety` | drunk | The Duros thug sits drunk and snoring at a table in the bar. |
| `c13_voggathug1` | {CA}Vogga Thug{1} | `pair_conversation` | tense | One Vogga thug conspires face to face with his partner about the trouble Vogga causes for them all. |
| `c14_voggathug2` | {CA}Vogga Thug{2} | `pair_conversation` | tense | The second Vogga thug conspires face to face with his partner about the trouble Vogga causes for them all. |
| `c15_twilekdomo` | Twi'lek Domo | `trio_huddle` | focused | The Twi'lek Domo huddles with two dancers to drill their routine for Vogga. |
| `c16_dancer` | Dancer | `trio_huddle` | lively | The dancer huddles with the Domo and another dancer to drill their routine for Vogga. |
| `c18_dancer` | Twi'lek Dancer{2} | `trio_huddle` | lively | The dancer huddles with the Domo and another dancer to drill their routine for Vogga. |
| `c00_tt_1` | {JDM}Twik's Thug | `guard_watch` | tense | Twik's thug stands watch around the pazaak den as one of Twik's enforcers. |
| `c01_tt_2` | {JDM}Twik's Thug | `guard_watch` | casual | The second Twik thug stands watch around the pazaak den as one of Twik's enforcers. |
| `c02_dahnis` | {JDM}Dahnis | `cantina_patron` | lively | Dahnis gambles and drinks at the pazaak den, greeting a big winner. |
| `c03_doorguard` | {JDM}Door Guard | `guard_watch` | casual | The door guard stands watch at the pazaak den entrance and checks passwords. |
| `c06_geredi` | {JDM}Geredi | `cantina_patron` | focused | Geredi plays pazaak at the den and warns a player that he must be willing to lose. |
| `c07_twik` | {JDM}Twik'gar | `casual_idle_variety` | casual | Twik'gar lingers outside the pazaak den as a local fixer who needs to find Geredi. |
| `c09_bartender` | {CA}Bartender | `merchant_attend` | casual | The bartender attends the bar and serves drinks to seasoned spacers. |
| `c19_kaalanah` | Kaalah-Nah | `casual_idle_variety` | casual | Kaalah-Nah the street vendor works a stationary pitch, hawking her wares and asking spare travelers for credits. |

## Flagged for Neon

- Kaalah-Nah is a non-humanoid street vendor, but as a prominent stationary vendor with a
  clear pitch she earned the `casual_idle_variety` exception rather than staying
  `do_not_touch`.
- The pazaak droid S4-C8 (`c08_drdplay`) is a prominent stationary non-humanoid, but he is a
  droid rather than a shopkeeper, organizer, or host, so he was left `do_not_touch`.
- Twik's two thugs (`c00_tt_1` and `c01_tt_2`) and Twik'gar are clustered within about two
  metres but none of them are mutually facing, so they were left as separate guard watches
  and a fixer idle rather than being forced into a pair or trio.
- Dahnis and Geredi were given `cantina_patron` as gamblers in the pazaak den and bar; the
  den is a social hall rather than a strict cantina, so this is a judgment call.
- Fourteen `do_not_touch` entries are scripted gamblers and sitting patrons plus the pazaak
  droid. No corpses among the eligible NPCs.
