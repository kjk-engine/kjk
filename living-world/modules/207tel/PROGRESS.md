# Progress — `207tel` (Citadel Station - Cantina)

Batch 3 text-only pass. No room screenshots were rendered; the choreography was authored
from the scene dump and checked with the deterministic validator.

## Summary

| Metric | Count |
|---|---|
| Total NPCs | 32 |
| Active choreography assigned | 11 |
| `do_not_touch` | 21 |
| `pair_conversation` pairs formed | 3 |
| `trio_huddle` trios formed | 0 |
| Validator result | `OK 207tel (32 assignments, 0 warnings)` |

### Active assignments

| `npc_id` | Character | Preset | Tone | Notes |
|---|---|---|---|---|
| `c05_telm03s` | Telosian{M03s} | `pair_conversation` | `lively` | A Telosian man leans in and chats with the Telosian woman right beside him over Czerka and the war. |
| `c06_telf01s` | Telosian{F01s} | `pair_conversation` | `lively` | A Telosian woman answers the Telosian man beside her about inflated prices and new Czerka jobs. |
| `c07_207_falt` | Corrun Falt | `cantina_patron` | `casual` | Corrun Falt, a Czerka officer, sits among the crowd as an ordinary patron of the cantina. |
| `c09_telm03s` | Telosian{M03s} | `cantina_patron` | `lively` | A Telosian patron joins the cantina chatter about Czerka's mercenaries getting out of hand. |
| `c15_swoopmc` | Race Master | `merchant_attend` | `lively` | The Race Master attends his post at the fancy desk and the swoop track monitor, running the racing circuit. |
| `c16_mebla` | Mebla Dule | `cantina_patron` | `lively` | Mebla Dule plays pazaak at his table as a lively patron of the cantina. |
| `c20_doton` | Doton Het | `cantina_patron` | `focused` | Doton Het concentrates on his pazaak games as a focused patron in the cantina. |
| `c22_rep_sold` | Republic Soldier | `pair_conversation` | `tense` | A Republic soldier holds a tense conversation with the Onderon soldier beside him about their two worlds. |
| `c23_ond_sold` | Onderon Soldier | `pair_conversation` | `tense` | An Onderon soldier answers the Republic soldier beside him over the treasury and Onderon's place in the sector. |
| `c30_commf` | Telosian | `pair_conversation` | `casual` | A Telosian patron chats casually with the Telosian patron seated right beside him. |
| `c31_fatcomm` | Telosian | `pair_conversation` | `casual` | A Telosian patron answers the Telosian patron beside him about Czerka and the crime syndicate. |

## Flagged for Neon

- Mebla Dule (`c16_mebla`) sits at a pazaak table with two luxurious chairs 0.7 m and 0.9 m
  away, so `sit_relax` would also be valid. I chose `cantina_patron` because he is an active
  card-playing patron rather than someone merely resting. Neon may prefer the seated pose.
- Corrun Falt (`c07_207_falt`) is a Czerka officer, not a vendor or guard. I treated him as a
  cantina patron because he sits among the crowd; if the scene wants him read as staff, a
  different preset may suit better.
- The two Gamorrean bodyguards (`c00_g_gam_luxa`, `c01_g_gam_luxa`) are `[NON-HUMANOID]` and
  stay `do_not_touch`. Nineteen further NPCs are `[LOCK:SCRIPTED]` (Luxa, the bartender droid,
  the Bith musicians, the Twi'lek dancer, the exchange lieutenants, and the seated patrons), so
  they stay `do_not_touch` as well.