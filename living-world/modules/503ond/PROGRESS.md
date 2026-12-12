# Progress — `503ond` (Onderon - Iziz Cantina)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 33 |
| Active choreography assigned | 9 |
| `do_not_touch` | 24 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 503ond (33 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_bahima` | Bahima | `merchant_attend` | casual | Bahima, the first class bartender, tends the bar of the Iziz Cantina and sees to the patrons. |
| `c11_jonra` | Jonra Far | `cantina_patron` | casual | Jonra Far, the Twi'lek patron, shares a drink and talks about General Vaklu in the cantina. |
| `c12_vix` | Vix | `inspect_prop` | lively | Vix, the swoop-mad Rodian, examines the Onderon swoop track monitor with excitement. |
| `c14_msadaar` | M'sadaar | `cantina_patron` | subdued | M'sadaar keeps quiet and grumpy at the bar, nursing a drink and eyeing the pazaak cards. |
| `c07_npc_bthug` | Thug | `cantina_patron` | tense | The armed thug drinks in a tense manner and sizes up the stranger in the cantina. |
| `c08_npc_bthug` | Thug | `cantina_patron` | tense | The armed thug keeps a tense posture over his drink near the oil puddle. |
| `c20_npc_bthug` | Thug{M} | `cantina_patron` | subdued | The armed thug keeps a subdued, watchful posture beside the dancing girl hologram. |
| `c13_qimtiq` | Qimtiq | `cantina_patron` | tense | Qimtiq, the Quarren, keeps a tense manner and barks at miscreants and swoop racers in the cantina. |
| `c19_npc_bthug` | Thug{M} | `cantina_patron` | tense | The armed thug stands on his own with a tense posture in the cantina. |

## Flagged for Neon

- Bahima (`c00_bahima`) is the cantina's first class bartender, so he earns `merchant_attend`
  rather than `cantina_patron`.
- Vix (`c12_vix`) earns `inspect_prop` on the Onderon swoop track monitor because his dialogue
  is all about swoop racing and the monitor sits 2.7 meters from him. If the prop reading is
  too strong, give him `cantina_patron` with a lively tone.
- Qimtiq (`c13_qimtiq`) says "Out of my bar, miscreant," which could read as the cantina
  owner. He earns `cantina_patron` with a tense tone as a grumpy regular. If he reads as the
  owner, move him to `merchant_attend`.
- No pairs or trios were formed. Bahima faces M'sadaar at 1.6 meters, but a pair needs the
  same preset on both and the bartender is `merchant_attend` while M'sadaar is
  `cantina_patron`. The two armed thugs `c08_npc_bthug` and `c20_npc_bthug` stand 3.5 meters
  apart but face away from each other, so they stay individual patrons.
- The 24 `do_not_touch` NPCs are the scripted regulars (the many `Patron{Sitter}` figures),
  the three Twi'lek Dancing Girl holograms ([LOCK:HOLOGRAM]), and the scripted quest and staff
  NPCs (Gormo, Kiph, Nikko, Sakarie, Xaart, Panar, the waitress, and the commoner patrons).
