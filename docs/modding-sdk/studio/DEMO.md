# kjk Studio End-to-End Demo

This walkthrough exercises the full kjk Studio loop — opening a level, editing it, saving directly into a standard `engine_api = "0.4"` mod folder, test-playing with an ephemeral `--profile` and isolated test saves, packing into a `.kjkmod` archive, and verifying the package.

All commands below use `--headless` so the walkthrough runs cleanly on CI runners and remote terminals as well as interactively (omit `--headless` and `--cmds` to use the Studio window).

## 1. Short Demo — Proving Ground (no game install required)

The built-in `course` proving ground runs without a KOTOR 1 or KOTOR 2 install. The `.github/workflows/studio.yml` workflow executes these exact steps on Linux and Windows.

Build both binaries:

```bash
cargo build --release -p launcher -p studio
```

Create a new Studio mod folder on `course`, add a collision box and a point light, and save:

```bash
WORK="$(mktemp -d)"
export KJK_HOME="$WORK/kjk-home"
MOD="$WORK/demo-course"

./target/release/kjk-studio k1 course \
  --project "$MOD" \
  --headless \
  --cmds "edit box 0 4 0.5 2 2 1; edit add light point 0 4 2; edit save; quit"
```

Verify the saved mod folder contains `mod.toml` and `areas/course.toml`, validate it with `kjk mod check`, pack it into a `.kjkmod` archive, and verify the archive:

```bash
./target/release/kjk mod check "$MOD"
./target/release/kjk mod pack "$MOD" --out "$WORK/demo-course.kjkmod"
./target/release/kjk mod verify "$WORK/demo-course.kjkmod"
```

Launch a headless test-play session using an ephemeral `--profile` and isolated test-save folder under `studio/test-saves/<mod-id>`:

```bash
PROFILE="$WORK/demo-profile.toml"
cat > "$PROFILE" <<EOF
schema_version = 1
name = "studio-demo"
game = "k1"

[[layers]]
name = "demo-course"
kind = "mod_folder"
path = "$MOD"
EOF

KJK_SAVES="$KJK_HOME/studio/test-saves/demo-course" \
  ./target/release/kjk --profile="$PROFILE" play --stage=course --headless --cmds "wait 30f; quit"
```

## 2. Full Demo — Ebon Hawk (`ebo_m12aa`, requires a KOTOR 1 install)

With KOTOR 1 installed (auto-discovered or via `KJK_KOTOR1`):

1. **Open, edit, and save** `ebo_m12aa` into a mod folder:

```bash
WORK="$(mktemp -d)"
export KJK_HOME="$WORK/kjk-home"
MOD="$WORK/ebon-hawk-demo"

./target/release/kjk-studio k1 ebo_m12aa \
  --project "$MOD" \
  --headless \
  --cmds "edit box 0 0 0.5 1.5 1.5 1.0; edit add light point 0 0 2.2; edit save; dump studio_dump; quit"
```

`$KJK_HOME/logs/<run>/studio_dump.json` (or `kjk-artifacts/runs/<run>/studio_dump.json` in `probes` builds) records the saved project, box, and light under `facts.editor`.

2. **Test-play headless** through an ephemeral `--profile` with isolated test saves (`KJK_SAVES`), never writing into the KOTOR 1 install:

```bash
PROFILE="$WORK/ebon-hawk-profile.toml"
cat > "$PROFILE" <<EOF
schema_version = 1
name = "ebon-hawk-demo"
game = "k1"

[[layers]]
name = "ebon-hawk-demo"
kind = "mod_folder"
path = "$MOD"
EOF

KJK_SAVES="$KJK_HOME/studio/test-saves/ebon-hawk-demo" \
  ./target/release/kjk --profile="$PROFILE" play --stage=ebo_m12aa --headless \
  --cmds "wait 30f; dump play_dump; quit"
```

3. **Check the mod.** The mod folder is finished after this. The other two commands show that the folder also makes a valid `.kjkmod` file, which a maker can share in place of the folder:

```bash
./target/release/kjk mod check "$MOD"
./target/release/kjk mod pack "$MOD" --out "$WORK/ebon-hawk-demo.kjkmod"
./target/release/kjk mod verify "$WORK/ebon-hawk-demo.kjkmod"
```

The `.kjkmod` archive automatically excludes `.kjk-studio/` workspace metadata and passes `kjk mod verify` cleanly.
