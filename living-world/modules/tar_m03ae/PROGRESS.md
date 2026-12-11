# Progress — `tar_m03ae` (Taris - Javyar's Cantina)

Batch 2 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 27 |
| Active choreography assigned | 12 |
| `do_not_touch` | 15 |
| `pair_conversation` pairs formed | 0 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK tar_m03ae (27 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c00_gelrood031` | Gelrood | `cantina_patron` | lively | Gelrood works the Pazaak tables of Javyar's Cantina as a lively patron who invites strangers to play a hand. |
| `c02_holdan031` | Holdan | `cantina_patron` | subdued | Holdan lingers in the Cantina in a subdued, distracted manner, brooding over the end of his affair with Dia. |
| `c05_zax031` | Zax | `casual_idle_variety` | focused | Zax runs the bounty office in the Cantina and keeps a businesslike, focused air at his post. |
| `c06_bountyhunt031` | Bounty Hunter | `cantina_patron` | casual | This bounty hunter relaxes in the Cantina and chats about the bounties Davik puts out in a casual manner. |
| `c07_bountyhunt032` | Bounty Hunter | `cantina_patron` | tense | This bounty hunter eyes newcomers warily in the Cantina and warns them off his contracts in a tense manner. |
| `c08_bountyhunt033` | Bounty Hunter | `cantina_patron` | lively | This bounty hunter greets the swoop race winner in the Cantina with a lively, excited air. |
| `c13_mission031` | Mission | `cantina_patron` | lively | Mission Vao works the Cantina as a Lower City local and greets strangers in an energetic manner. |
| `c14_rodian033` | Rodian | `inspect_prop` | focused | This Rodian Pazaak player studies the cards on his table with a focused air. |
| `c15_rodian034` | Rodian | `inspect_prop` | casual | The other Rodian Pazaak player leans over the cards in a casual manner. |
| `c16_zaalbar031` | Zaalbar | `cantina_patron` | tense | Zaalbar stands among the Cantina patrons with a gruff, tense air and lets strangers bother him at his own pace. |
| `c24_bibsurool` | Bib Surool | `casual_idle_variety` | tense | Bib Surool snaps at interruptions in a tense manner while he tries to audition a dance partner for the Cantina. |
| `c25_lynsekla` | Lyn Sekla | `casual_idle_variety` | focused | Lyn Sekla concentrates on her dance audition with a focused air and asks for no distractions. |

## Flagged for Neon

- Bib Surool and Lyn Sekla face each other at 3.67 m, just beyond the 3.5 m limit for
  `pair_conversation`, so both keep `casual_idle_variety` with contrasting tones. If the pair
  distance ever loosens, the two are a natural pair because Bib is auditioning Lyn as a dance
  partner.
- Mission Vao and Zaalbar call themselves the official greeters of the Lower City, but they
  stand 6.8 m apart, too far for a pair, so each keeps `cantina_patron`.
- Zax is a non-humanoid Huttese, so he got `casual_idle_variety` under the prominent
  stationary organizer exception because he runs the bounty office.
- Ja'Gatcha, the two-headed onlooker, stays `do_not_touch` because it is neither a shopkeeper
  nor an organizer.
