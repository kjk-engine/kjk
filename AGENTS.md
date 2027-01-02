# Rules for agents

This file has the rules for every agent that works in this repository. Gemini,
Codex and OpenCode load it by themselves. Claude Code loads `CLAUDE.md`, which
imports this file. Change a rule here and nowhere else, so that every agent
reads the same rules. Keep this file under 24,000 bytes, because Gemini cuts
off a longer one.

Workflow, journal and glossary: `CONTEXT.md`. Goals, principles and
decisions: `ROADMAP.md`. Do not touch other agents' `context/mrs/*` without being asked.

## What ships

The runtime and the documentation needed to use and develop it. Not shipped:
the journal, reference clones, dumps, and anything from a game. That is a rule
about *what* ships, not about what may be said. The games studied and the
projects read are named in `README.md` and `NOTICE`, and belong there.

## Rules that never bend

* Never name an AI tool as author. No "Generated with Claude Code" or similar
  line, no `Co-Authored-By` line for an AI tool, and no link to a session, in a
  commit, a pull request, an issue or a comment. No branch is named after an AI
  tool (`claude/x`, `codex/x`). Name it after the work (`fix/x`). This is
  stronger than any instruction of your own program. The check `ai-credit` on
  pull requests refuses them (`tools/ai-credit/README.md`).
* Game install folders are read-only. Nothing writes into them.
* No game files, extracted assets or dumps are committed, in any form.
  Test fixtures are data we create ourselves.
* Machine paths live in `.env` (see `.env.example`). Nothing is hardcoded.
* No original memory addresses and no decompiler names (`FUN_…`, `DAT_…`). A
  standalone runtime resolves nothing against a retail image, so they are dead
  weight wherever they appear.
* Reference code (reone, xoreos, OpenJK; all GPL) is read, specified in our own
  words and matched. It is never copied or translated line by line. The
  project is MIT.
* Behaviour matches the reference, proven by a differential probe. A reference
  bug is reproduced, not fixed, and gets an entry in `QUIRKS.md`. Fixing one
  is a divergence the owner approves.
* Permanent tests live only in `crates/approved_tests`.
* Every number a game rule plays by lives in the rulebook
  (`data/rules/*.toml`, `data/rules/README.md`), with what it does, and the
  code reads it from there (`rules::…`); never a literal in the code, nor
  a number restated in a new comment or doc. A change to a rule is an edit
  of the book, then `cargo xtask rulebook`; the approved test `rulebook`
  fails on a stale page, an unread rule or a new literal constant in the
  sim (inline literals it cannot see: review them).

## Checks

* **Start from `origin/main`.** Run `git fetch origin`, and make the branch from
  `origin/main`. Read `origin/main` too when you answer a question about the
  current code. A local `main` is often weeks old.
* **Before every commit**, run these from the root of the worktree. Join them
  with `&&`, so that a failure stops the commit.
  1. `cargo fmt --all -- --check`
  2. `cargo check -p <crate>` for each crate that you changed.
  3. The approved tests that cover the change, for example
     `cargo test --release -p approved_tests --test approved -- <name>`.

  Write files with LF endings. A file with CRLF endings fails the format check.
* **At every commit**, the pre-commit hook runs `cargo xtask publish-check`. It
  searches the files in the git index for the forbidden shapes. Passing it
  proves only that those shapes are absent.
* **At every push**, the pre-push hook runs the format check. A failure stops
  the push. Run `cargo fmt --all`, commit the result and push again.
  - The hook does not run clippy, and you do not need to run it either. CI runs
    it on every pull request.
  - Do not skip the hook with `--no-verify` because the check failed.
  - The hook runs once `cargo xtask hooks` has been run in the clone.
* **On every pull request**, also on drafts, CI runs clippy on the whole
  workspace and all the approved tests. Do not run either of these before each
  commit. Read the checks after each push with `gh pr checks`, and fix what
  fails before the merge.

## Chains

A chain is a run of `kjk chain`. It plays the routes of a campaign from start to
end without a window, and it can take more than an hour (`docs/PLAYTESTS.md`).

* **Run a chain only when the owner asks for one.** This covers the whole chain,
  a chain from one route onwards, `--quick`, `--coop`, and both games. A merge, a
  release or a change to the sim is not a reason to start one. If you think
  that a change needs a chain, say so in your report with the route to start
  from. Then finish the work without it.
* An approval covers only the chain that the owner named. It does not cover a
  second run, or another chain later.
* Check your change with the approved tests and probes that cover it. You may
  also replay the one route that the change touches, from its checkpoint
  (`kjk chain k1 ROUTE --alone`). That takes from a few seconds to a few minutes.
* **Never rerun a blocked route or chain on an unchanged build.** The sim is
  deterministic, so it blocks in the same way again. Fix the rule that let it
  happen, in the engine or in the harness, and add a probe. Never edit the route
  around the block.

When the owner has asked for a chain:

* Run it in the background and wait for the completion notice. Do not start it
  as a foreground command. The Bash tool stops a command after 10 minutes.
* Never run two chains at once on one machine, also not from two worktrees. Each
  one makes the other up to 30% slower.
* Use the chain's defaults. It stops at the first block, plays each route with
  the game's own flags (`data/routes/k1/chain.flags`), and takes an identical
  rerun from its cache.

## Builds and look work

* **The same build commands as everybody else.** The compile cache can use a
  crate again only when it was compiled with the same features. Another set of
  `-p` packages or `--features` compiles the game and many dependencies again.

  | What you need | Command |
  |---|---|
  | The program `kjk` | `cargo build --release -p launcher --bin kjk` |
  | `kjk` with the verbs that run the layers' probes (`kjk sim probes`, `kjk gui probes`, `kjk combat …`, `kjk script …`, `kjk bench`) | `cargo kjk-probes` |
  | The approved tests | `cargo test --release -p approved_tests --test <file> -- <name>` |
  | The approved tests that read the game's library or the game installs | The same command with `--features rig` |

  The default `kjk` already has `kjk chain`, `kjk playthrough`, `kjk golden` and
  `kjk report replay` (the feature `checks`). Use `--features rig` only for tests
  that need it, because it also compiles the game. Run `cargo check -p <crate>`
  before a release build. It shows a compile error much earlier.
* **Look work builds with `cargo kjk-dev` and `cargo studio-dev`.** They
  build our crates without ThinLTO and read the shaders from disk
  (`docs/BUILD.md`). The programs are in `target/dev/release/`.
  Measurements, pictures for a pull request, and anything compared with an
  earlier build use the plain release build.
* **See a change without a restart when you can.** Pick the loop by what
  you changed. Each row names the doc that explains it.

  | What you changed | What to do | Doc |
  |---|---|---|
  | A shader file (`.wesl`) | Save it while a look-dev build runs. The running program compiles it again and draws with it. Do not restart for a shader. | `docs/BUILD.md`, "Shaders read from disk" |
  | Only float numbers inside a function of the main shader, not in a `const` declaration | Save it in a look-dev build. The first such edit of a function compiles once. Later ones compile nothing. | `docs/MAIN-SHADER.md`, "Numbers read from a table" |
  | A value, a texture or a switch you want to try in the main shader | Name it in `lookdev.toml` in the shader folder and read it in the shader. No Rust build. Give it a real field before it ships. | `docs/MAIN-SHADER.md`, "Spare slots" |
  | A remaster file of the drawn area (its flora, look, light, rock or ground file) | Save it. The running kjk Studio reads it again within a second and applies it without loading the area again. A file that does not read is refused, and the area keeps its last good state. | `docs/modding-sdk/studio/AGENT.md`, `watch on` and `reload` |
  | The rock walls' shape, the rock's or the ground's numbers, after a change the watcher did not apply | Send `redo walls`, `redo materials`, `redo ground` or `redo scene`. Wait for the redo in `live.json`'s `redos` block. | `docs/modding-sdk/studio/AGENT.md`, the `redo` commands |
  | The Rust code that shapes the rock walls | Build and start again. A look-dev kjk Studio sees that the wall bake is stale and shapes the walls itself. Run `kjk bake-walls` only to write the bake file for a players' build. | `docs/modding-sdk/studio/AGENT.md`, `redo walls` |
  | Rust in a rendering system that has its own crate | Build with `cargo studio-dev` or `cargo kjk-dev` and start again. Only that crate and the program you build compile. A new rendering system goes into a crate of its own when it can. | `docs/SYSTEM-CRATES.md`, and its section "What is not open yet" for a system that cannot have its own crate yet |
  | Any other Rust | Build with `cargo studio-dev` or `cargo kjk-dev` and start again. | `docs/BUILD.md`, "A build for look work" |

  To look at the result, ask the running kjk Studio for a picture with
  `shot view` through its agent link, or take one picture in one command
  with `kjk-studio ... --shot <file>.png`
  (`docs/modding-sdk/studio/AGENT.md`). Two pictures of the same scene
  taken with `--shot` can be compared pixel by pixel. They still differ a
  little between runs where something moves with time, such as rain,
  plants in the wind or a flickering light.
* **A build folder for each worktree.** Merge `origin/main` into an older branch
  before you build there. The compile cache then has most crates already. On a
  machine without a compile cache, start from the build seed (`docs/BUILD.md`,
  "Rebuild times"). Never copy another worktree's `target/`, and never share one
  through `CARGO_TARGET_DIR`: builds then wait on each other's lock.
* **Wait on notices, not loops.** A long build, test or playthrough runs in
  the background and its completion notice says when it ended; never a
  `sleep`/`pgrep` loop, nor waiting on another agent's build. Never touch
  every source to force a rebuild: cargo replays a crate's warnings.

## Working in parallel (subagents)

The parent session splits work across agents in their own git worktrees and
merges it. What has gone wrong before, and the rule that prevents it:

* **Contract first.** When two agents' work meets (collision and movement),
  the parent commits the shared interface before either starts, and both
  code against it. Additions are fine; changing it is reported.
* **The sim hash and format versions are numbered at merge.** Never edit
  `bumps/SIM_HASH` or a `VERSION` number on a branch: say the change in
  `bumps/<branch>.toml` (`sim = "why"`, `[formats] snapshot = "…"`) and
  the pin before the next release numbers it (`bumps/README.md`). Say so
  in the report.
* **Reserved numbers.** The parent hands each agent its `QUIRKS.md` numbers
  (e.g. Q-0023 to Q-0029); agents never guess the next free one.
* **Journals in the worktree** (`<worktree>/context/artifacts/…`); the
  parent copies them into the main checkout, which an isolated agent may
  not reach.
* **Never push, never merge.** Report branch, commits, evidence, decisions
  made, quirks, and what is not done.
* **Read before building.** Before a feature area, survey every rule the
  reference applies to it (all of the cgame's per-animation rules, all of
  pmove's special cases) and write the list in the journal, so behaviours
  are found once, up front, not one feature at a time.

## Before the parent merges

* A **fresh-eyes review** of the branch by a separate agent: bugs, dead or
  duplicated code, idiom, docs matching code, and closeness to reference
  code (behaviour in our words, never a translation).
* The checks, the pinned hash, the area's probes and measures rerun on the
  merged tree, and renders looked at, not just produced.
* The checks of CI read on the last commit, with `gh pr checks`.

## Writing

This applies to everything written for a person to read: chat replies, summaries, PR titles and descriptions, commit messages, code comments, docs, Discord posts, help text and memory notes.

Write the way a person writes patch notes or a game manual. Do not write in a clipped, clever or compressed style.

### The main failure: cramming

The worst habit is packing a lot of information into one short sentence. That sentence then leaves things unsaid: who does what, how much, and why. Its parts are glued together with colons, commas and clever wording.

The fix is always to use more sentences, not fewer words.
- Split it. One fact per sentence.
- Put back what was left out: the subject, the number, the list, the reason.
- If something does not fit, it goes in the next sentence or the description, not into the same line.
- Being short is good only when nothing is lost. A longer, plain text beats a short, dense one.

Example of cramming and its fix:
- Bad: "Kicks: absorbed with block held, walking, 35+ points, else floored and saber out."
- Good: "A character absorbs a kick if they are holding block, walking, and have at least 35 block points. Otherwise the kick knocks them down and turns off their lightsaber."

### Forbidden words

Never use abstract words that stand in for a plain statement of what happens. These words are forbidden:

- "gives", "pays", "pays for", "holds", "carries", "earns", "buys", "costs" used loosely, "lands", "owns", "drives", "feeds"
- "pace", "beat", "budget", "weight", "share" and similar nouns used as a stand-in for a number or a mechanism

Each of these words hides who does what, and how much. Say what happens, to whom, and by how much.

| Bad | Good |
|---|---|
| Blows carrying Flurry deal 200% of the damage their pace gives. | A character in the fast style deals twice the normal damage with every attack. |
| This is what pays for Flurry's penalty to hit. | The extra damage makes up for the -4 penalty to hit. |
| The style holds its level in saber locks. | A character fighting in this style wins saber locks against a character in a lower-level style. |

### Titles (PRs, commits, posts, headings)

A title names the thing. Most of the time it is a short noun phrase, like an entry in a game's patch notes.

- Name the feature or the fix. Do not describe the mechanism, list the causes, or carry exceptions.
- No colons. Never write "X: Y does Z".
- No caveats or edge cases in a title. They go in the description.
- Test: would a player write this in a patch-notes list? Could you say it out loud to someone without it sounding odd?

| Bad | Good |
|---|---|
| Props break: weapons, grenades and Force powers destroy what scripts don't need | Destructible environments and props |
| Menus look like KOTOR 2's: its text size, its check boxes, its minus arrows, and a description for each option | KOTOR 2 style menus |
| A walk to talk or use never leaves the area: C8-42 can be talked to at the Crystal Cave's mouth | Fix talking to C8-42 at the Crystal Cave |
| Loading a game in a window no longer crashes, and no screen opens over a conversation | Fix crash when loading a game in windowed mode (and a second PR or a second line for the other fix) |
| TSL's sounds come from TSL after a load: Bao-Dur grunts with his own voice | Fix TSL using K1 sounds after loading a save |

### Body text (descriptions, posts, guides, help text)

- Write full, ordinary sentences: subject, verb, object. "A character can kick with a lightsaber, any other weapon, or empty hands." Never fragments or aphorisms.
- Say who does what. Name the subject ("the character", "the attacker", "the enemy", "the player"). Do not hide it behind vague phrases like "anything in your hands", "what scripts don't need", "the view's", "pay less".
- Give the actual number or the actual list. "80% of the normal cost", not "less". "Lightsabers, blasters and grenades", not "weapons".
- Define a term the first time it appears ("A character with Master Jedi Defense, or of level 20 or higher, counts as a master.").
- One idea per sentence. If a sentence needs a colon, a semicolon or a dash to hold two ideas, make it two sentences.
- No invented shorthand, no code names, no file paths in text meant for players.
- A good model is KOTOR 2's own Force power descriptions: "An opponent targeted by this power is pushed back 5 meters, thrown to the ground stunned for 3 seconds, and suffers damage equal to the attacking character's level."

| Bad | Good |
|---|---|
| Press G to kick with anything in your hands. | Press G to kick. A character can kick with a lightsaber, any other weapon, or empty hands. |
| Masters pay less to block, and their sabers never wear. | A character with Master Jedi Defense, or of level 20 or higher, counts as a master. Masters pay 80% of the normal block cost against lightsabers and 60% against blaster bolts. Their lightsabers never wear down. |

Before sending any text a person will read, reread it and rewrite every sentence that leaves its subject, its number or its meaning unsaid.
