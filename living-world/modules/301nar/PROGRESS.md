# Progress — `301nar` (Nar Shaddaa - Refugee Landing Pad)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 34 |
| Active choreography assigned | 23 |
| `do_not_touch` | 11 |
| `pair_conversation` pairs formed | 1 |
| `trio_huddle` trios formed | 2 |
| Validator result | `OK 301nar (34 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c03_ratrin` | Ratrin Vhek | `casual_idle_variety` | tense | The smuggler idles tensely while arguing that the ship the Exile flew is his. |
| `c04_oondar` | Oondar | `casual_idle_variety` | casual | The Duros wanders the pad looking for the Rodian he was promised. |
| `c21_granthug` | JDM Thug | `guard_watch` | tense | The thug stands watch over the spice den as a posted enforcer. |
| `c22_thugboss` | JDM Thug Boss | `trio_huddle` | focused | The boss huddles with Squik and a thug to confer over the spice business. |
| `c23_squik` | JDM Squik | `trio_huddle` | focused | Squik joins the boss and a thug in a close huddle at the spice cases. |
| `c26_tranthug` | JDM Thug | `guard_watch` | subdued | The thug keeps a subdued watch over the spice den entrance. |
| `c27_tranthug` | JDM Thug | `trio_huddle` | focused | This thug joins the boss and Squik in the spice den huddle. |
| `c01_duros` | Tienn Tubb | `casual_idle_variety` | tense | Tienn Tubb idles tensely, muttering about where he left his hydrospanner. |
| `c07_refugee` | Refugee | `casual_idle_variety` | subdued | The refugee begs for a few credits in a worn-out manner. |
| `c28_refugee3` | Refugee 3 | `casual_idle_variety` | subdued | This refugee wheedles the Exile for help in a grateful voice. |
| `c33_vossk` | Vossk | `guard_watch` | tense | The Vossk street thug watches the landing pad as a posted enforcer. |
| `c19_rodian` | Nodobo | `casual_idle_variety` | lively | Nodobo the Rodian marvels at the beauty of Nar Shaddaa. |
| `c02_rutum` | Rutum | `pair_conversation` | tense | Rutum talks nervously with Exchange Thug 2 while being extorted. |
| `c06_exchangethug2` | Exchange Thug 2 | `pair_conversation` | tense | Exchange Thug 2 faces Rutum and presses the extortion. |
| `c09_kodin` | Kodin | `merchant_attend` | casual | Kodin attends his post, handing out a rusty droid that needs repair. |
| `c10_exchangethug4` | Exchange Thug 4 | `trio_huddle` | tense | Exchange Thug 4 huddles with the other thug and the refugee. |
| `c11_exchangethug3` | Exchange Thug 3 | `trio_huddle` | tense | Exchange Thug 3 joins the tense huddle around the refugee. |
| `c12_refugee2` | Refugee 2 | `trio_huddle` | subdued | The grateful refugee stands in the huddle, thanking the Exile. |
| `c14_modo` | Modo So | `merchant_attend` | subdued | Modo So attends the racing office desk, apologizing for the accident. |
| `c16_borna` | Borna Lys | `casual_idle_variety` | casual | Borna Lys greets offworlders with a casual air. |
| `c20_geeda` | Geeda | `merchant_attend` | lively | Geeda attends her post and offers her services to spacers. |
| `c24_exchangethug1` | Exchange Thug 1 | `guard_watch` | subdued | Exchange Thug 1 keeps a subdued watch over the pad corner. |
| `c25_quello` | Quello | `casual_idle_variety` | tense | Quello calls out tensely at the Exile, then seems to ignore him. |

## Flagged for Neon

- C-9-T9 (protocol droid, `[NON-HUMANOID]`) stays `do_not_touch`. If Neon considers him a prominent stationary attendant of the landing pad, he could earn the non-humanoid exception with `casual_idle_variety`.
- Tienn Tubb mutters about a lost hydrospanner, which reads like a tinker, but no machinery sits within 2.5 m. The only nearby placeable is `p018_tienninvis` at 2.9 m, which is not a notable prop to examine, so he gets the safe idle default.
- The extortion pair (Rutum and Exchange Thug 2) sits 3.46 m apart, close to the 3.5 m partner limit. It validates, but it is worth a second look in game.
- The Exchange huddle places the grateful refugee between the two thugs who threatened her. The trio reads as the aftermath of the confrontation, but the tone split (tense thugs, subdued refugee) is deliberate.
- Three service characters share the hub room: Kodin (droid vendor), Modo So (race organizer), and Geeda (fixer). All get `merchant_attend` with distinct tones so the crowd stays varied.
