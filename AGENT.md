# For agents

Workflow, journal and glossary: `CONTEXT.md`. Goals, principles and
decisions: `ROADMAP.md`. Do not touch other agents' `context/mrs/*` without being asked.

## What ships

The runtime and the documentation needed to use and develop it. Not shipped:
the journal, reference clones, dumps, and anything from a game. That is a rule
about *what* ships, not about what may be said. The games studied and the
projects read are named in `README.md` and `NOTICE`, and belong there.

## Rules that never bend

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

`cargo xtask publish-check` greps what the git index would commit for the
forbidden shapes; the pre-commit hook runs it. Passing it proves only that
those shapes are absent.

## Working in parallel (subagents)

The parent session splits work across agents in their own git worktrees and
merges it. What has gone wrong before, and the rule that prevents it:

* **Contract first.** When two agents' work meets (collision and movement),
  the parent commits the shared interface before either starts, and both
  code against it. Additions are fine; changing it is reported.
* **The checks before every commit**, run from the worktree root:
  1. `cargo fmt --all -- --check`
  2. `cargo check -p <crate>` for each crate you changed.
  3. The approved tests that cover the change, for example
     `cargo test --release -p approved_tests --test approved -- <name>`.

  Chain them so a failure stops the commit. Write files with LF endings: a
  CRLF edit once failed the fmt check after it was committed.

  Do not run clippy on the whole workspace or all the approved tests before
  each commit. CI runs both on every pull request that changes more than
  documentation, and on draft pull requests too. The parent opens a draft pull
  request and reads its checks before the merge. This list is for agents, and it
  replaces "The gate, before every commit" in `CONTRIBUTING.md`.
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
* **Walkthroughs by what changed** (`docs/PLAYTESTS.md`): while working,
  the route the change touches, from its checkpoint (`kjk chain k1 ROUTE
  --alone`); before a merge, `kjk chain` from the first route the change
  can reach, and the whole chain to both endings after any change to the
  sim or the harness (an unchanged sim hash is no proof). A block is fixed
  by the rule that let it happen, engine or harness, with a probe, never
  by editing the route around it ("Keeping the chain robust").
* **Chains, the rules that save hours** (`docs/PLAYTESTS.md`, "Running
  the chain"):
  - **Never rerun a blocked route or chain on an unchanged build.** The
    sim is deterministic: it blocks the same way, byte for byte (the
    chain's cache answers such a rerun at once, from the run before).
    Fix the rule, rebuild, then replay that route from its checkpoint
    (`kjk chain k1 ROUTE --alone`), and the chain from it once it meets.
  - **Long chains in the background**, waiting for the completion
    notice: no `sleep`/poll loops, and no foreground command with a
    timeout over 10 minutes (the Bash tool's cap kills it, whatever
    timeout is asked).
  - **Never two chains at once on one machine**, across worktrees too:
    each costs the other up to 30% of its wall time.
  - The chain's own defaults are the ones to use: it stops at the first
    block (`--keep-going` plays on), plays each route with the game's
    chain flags (`data/routes/k1/chain.flags`: `--mighty --skill
    security=2`), and takes an identical rerun from its cache; none of
    them needs remembering.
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
* CI read with `gh run list` / `gh run view` after pushing.
