# The template `conversation`

The template `conversation` makes a mod with a character who talks with the player. The character's name is Daro Venn. He stands near the entrance of the South Apartments on Taris in KOTOR, and near the entrance of Dock Module 126 on Citadel Station in KOTOR II. `--kind merchant` makes a merchant with a shop, which `kjk mod guide templates merchant` describes.

## The files

| File | What it does |
| --- | --- |
| `records/character.rec.toml` | The character: his name, his looks and the place where he stands. |
| `records/conversation.rec.toml` | Everything that he and the player can say. |
| `override/my_mod_gift.nss` | A script that a line of the conversation runs. The player gets 100 credits. |
| `override/my_mod_met.nss` | A script that decides which line comes first. |

kjk compiles the `.nss` files when it loads the mod.

## What to change first

1. The lines in `records/conversation.rec.toml`.
2. The character's name and looks in `records/character.rec.toml`.
3. The place. It is the second record in `records/character.rec.toml`.
4. The scripts. `kjk mod guide records 8` describes scripts in mods.

A script's name has at most 16 characters, without `.nss`.

## See the result

This command runs the conversation without a window and prints every line and every script that ran. `--picks 1` always chooses the player's first answer.

```sh
kjk mod try . --talk my_mod --picks 1
```
