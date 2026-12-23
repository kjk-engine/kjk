# Bumps: numbered at merge

A branch never edits a format's version number (KJKS, KJKV, KJKR, …) or
the sim hash's pin (`bumps/SIM_HASH`; it was in the workflows until the
pin workflow's token proved unable to change them). Two
branches doing so took the same numbers and fought over the same lines:
111 re-pins, about a tenth of all commits, and 17 snapshot versions taken
twice. Instead a branch says what it changes in a file of its own here,
and the pin before a release numbers it.

## On a branch

Add `bumps/<branch-name>.toml` (any name ending in `.toml`; one per
branch, so no two branches touch the same file):

```toml
# The sim's hash moves on purpose (beyond a snapshot bump, which moves it
# anyway): why.
sim = "blasters fire KOTOR's bolt models"

# Each format whose encoding changes, with the line its version's history
# gets (the comment above its `VERSION`), said as the others are.
[formats]
snapshot = "a fighter carries its blaster's bolt model (`Fighter::bolt`)."
save = "a queued shot carries its bolt (`Action::Shoot::bolt`)."
```

The formats: `snapshot`, `save`, `replay`, `pack`, `gathered`, `install`, `bake`
(`crates/bumps/src/lib.rs`). Change a file's text as the branch goes on;
remove the file if the branch no longer changes anything.

While the file is there:

- Each format's version is one above `main`'s (the sim's `build.rs` adds
  the bumps pending), so the branch refuses `main`'s saves and snapshots
  and `main` the branch's, as a bump always did.
- Pending files are numbered in the order they reached `main`, never by
  name (`bumps::arrival`, read from git): first those on `main`, as its
  first-parent history added them; then the branch's own, as the branch
  added them; then any not committed yet, by name. A file merged later
  takes the next number even when it sorts first, so a number a build of
  `main` gave (and its saves carry) keeps its meaning through later merges
  and the pin. A branch numbers `main`'s files as `main` does (`origin/main`,
  else `main`: fetch to see its latest) and its own after them, as the merge
  will unless another merges first. Two or more pending files need the git
  history: a shallow clone is refused (CI checks out with `fetch-depth: 0`).
- `sim_determinism` still checks every way agrees, but leaves the final
  hash to the merge when the file has `sim` or bumps `snapshot`. Without
  a bump file the hash must stay `main`'s: an unexpected move fails, as
  before.

## Reading old saves

Players keep their saves across updates, so a bump of a format saves hold
(`save`, `snapshot`, `pack`) says how a save from before it is read, under
`[migrations]`, or the file says why such saves are refused:

```toml
[formats]
snapshot = "a swing's contact keeps whether its chance to be turned was drawn (`Contact::drawn`)."

[migrations]
snapshot = "old saves read `drawn = false`: no swing in a save is mid-contact"
```

```toml
breaking = "why old saves can't be read, and what the story restore keeps"

[formats]
snapshot = "…"
```

The build refuses a stored format bumped with neither, and a migration of a
format not bumped or not stored. `breaking` takes the owner's approval in
the pull request. While it is pending, that format's `OLDEST` is already
its version, so the branch refuses older saves as the merge will.

The decoder keeps the old read beside the new one, gated on the version
the bump gives, named after its file (`bumps/saber-duel-fixes.toml` is
`SABER_DUEL_FIXES`; `crates/sim/src/since.rs`). The name must start with a
letter and be new: one a pinned bump took, or another pending file has, is
refused. The gate reads that format's version wherever the bytes lie in a
save (a sheet in the snapshot, an item's facts in the scripts' state):

```rust
let drawn = if input.since(crate::since::snapshot::SABER_DUEL_FIXES) {
    input.bool()?
} else {
    false
};
```

- A field added: read from new versions; old ones get what an old save
  means (empty, `None`, the default). Most bumps are this.
- A field removed: old versions read it and drop it.
- A field whose meaning changed: read the old form, then convert it in
  `crates/sim/src/migrate.rs`, after the whole save is decoded.

`encode` writes only the current layout. The approved test
`old_saves_load` loads the fixture of every earlier version
(`crates/approved_tests/saves`), so a pull request whose old saves no
longer read fails there.

Report the change in the pull request as before ("KJKS +1"); its number
is the merge's.

## Pinning before a release

A merged bump file stays pending on `main` until someone pins it. That is
safe: `main`'s builds number each pending file as described above, and the
pin keeps those numbers. Pin once before each release.

`.github/workflows/pin.yml` runs only when started by hand (Actions → pin →
Run workflow, or `gh workflow run pin.yml`). It runs `cargo run -q -p bumps --bin pin`:
each bump, in the order the files reached `main` (as `main`'s builds numbered
them in between), takes the next version with its history line; the files are
removed; `sim_pin` verifies the pinned determinism checks (B through G) and
writes the new hash into `bumps/SIM_HASH` (and a format fixture if a stored
format moved). The result is committed as "Pinned at merge: …", naming every
version and the hash old → new, onto the `pin` branch made anew from `main`,
and the run dispatches `ci.yml` on `pin` for the full approved tests and
required checks. `main`'s ruleset takes no push, so the commit reaches it
through `pin`'s pull request (opened or updated by the run), merged by hand
like any other. The run can only open that pull request when Settings →
Actions → General allows GitHub Actions to create pull requests. Otherwise it
pushes `pin`, dispatches `ci.yml` on it, and fails, and the pull request is
opened from `pin` by hand. `git log --grep "Pinned at merge"` is the history.

`cargo xtask pin` runs the same logic locally (it edits the tree, commits
nothing), e.g. to see the numbers a merge would give.
