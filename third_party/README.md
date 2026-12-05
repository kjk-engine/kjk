# Crates of others

kjk builds the crates in this folder instead of the ones on crates.io. Each
one is a copy of a published crate with a small change. The workspace's
`[patch.crates-io]` table in `Cargo.toml` points cargo at these copies. They
are not members of the workspace.

## sp-fidelity 0.3.4

The copy is sp-fidelity 0.3.4 from crates.io, under the MIT licence in
`sp-fidelity/LICENSE.txt`. The crate's `vendor/` folder, which holds AMD's
original FidelityFX SDK sources, is left out because no build reads it. Its
notices are the ones that `LICENSE.txt` repeats.
