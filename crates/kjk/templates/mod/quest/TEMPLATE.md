# The template `quest`

The template `quest` makes a mod with a small quest. The character Daro Venn asks for a medpac, and he rewards the player with 200 credits and 100 experience points. He stands near the entrance of the South Apartments on Taris in KOTOR, and near the entrance of Dock Module 126 on Citadel Station in KOTOR II.

## The files

| File | What it does |
| --- | --- |
| `records/quests.rec.toml` | The quest's name and its entries in the journal. |
| `records/character.rec.toml` | The character: his name, his looks and the place where he stands. |
| `records/conversation.rec.toml` | Everything that he and the player can say. |
| `override/my_mod_wait.nss` | Decides whether the quest runs. |
| `override/my_mod_has.nss` | Decides whether the player has a medpac. |
| `override/my_mod_pay.nss` | Takes the medpac and rewards the player. |
| `override/my_mod_done.nss` | Decides whether the quest is finished. |

kjk compiles the `.nss` files when it loads the mod.

## How the quest works

1. The player says "I will bring you one." The line after it writes entry 10 into the journal.
2. The player comes back with a medpac and says "Here it is." The line after it writes entry 90 and runs the script `my_mod_pay`.
3. Entry 90 has `End = 1`, so the journal moves the quest to the completed quests.

## What to change first

1. The quest's name and texts in `records/quests.rec.toml`.
2. The lines in `records/conversation.rec.toml`.
3. The thing that the character wants. It is the item `g_i_medeqpmnt01` in the scripts `my_mod_has` and `my_mod_pay`.
4. The reward. The script `my_mod_pay` adds the credits and the experience points. To add an item too, write the line `CreateItemOnObject("name_of_item", oPlayer);` at its end. The name is the item's template, which can be a new item of the mod.
5. The place and the looks of the character in `records/character.rec.toml`.

A script's name has at most 16 characters, without `.nss`.

## See the result

These commands run the conversation without a window. They print every line, every script and every journal entry. The first one accepts the quest. The second one starts with the quest accepted and a medpac in the party's inventory.

```sh
kjk mod try . --talk my_mod --picks 1
kjk mod try . --talk my_mod --picks 1 --quest my_mod=10 --give g_i_medeqpmnt01
```
