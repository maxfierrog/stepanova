# Contributing

Anyone is welcome to contribute. Before starting on anything substantial, open
an issue or get in touch with a maintainer so your effort is well-placed.

## Before your first contribution

Read and agree to the [Contributor License Agreement](CLA.md). The pull request
template asks you to confirm this; a pull request cannot be merged without it.

## Workflow

Stepanova uses trunk-based development. `main` is the only long-lived branch
and must always build and pass CI.

1. Branch off `main` with a short-lived branch named `<kind>/<topic>`:

   | Kind     | For                                                        |
   | -------- | ---------------------------------------------------------- |
   | `feat/`  | New functionality.                                         |
   | `fix/`   | Bug fixes.                                                 |
   | `docs/`  | Documentation only.                                        |
   | `chore/` | Tooling, CI, dependencies, refactors without behavior change. |
   | `exp/`   | Throwaway experiments (e.g. probing device behavior).      |

   ```sh
   git switch main && git pull
   git switch -c feat/selection-anchors
   ```

2. Commit with short imperative subjects ("Add selection anchors", not "Added
   selection anchors").

3. Push and open a pull request into `main`. CI must pass.

4. Pull requests are **squash-merged**, and the branch is deleted afterwards.
   The pull request title becomes the commit subject on `main`, so make it a
   good one.

`exp/` branches are never merged as-is. When an experiment produces something
worth keeping, keep it (code on a `feat/` branch, and anything other contributors need to
know in [`docs`](docs)) and delete the experiment branch.

Releases are tags of the form `vMAJOR.MINOR.PATCH` on `main`, following
semantic versioning.

## Standards

- Code follows the [style guide](style.md), which is mandatory. Format with
  `cargo fmt`.
- Keep changes self-contained and small; under roughly 250 changed lines is a
  good target.
- Before pushing, run what CI runs:

  ```sh
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo device
  scripts/smoke.sh ../rmemu target/aarch64-unknown-linux-gnu/release/stepanova
  ```

  The last line runs the end-to-end smoke test on a running
  [emulator](docs/toolchain.md#emulator). CI also checks dependency licenses
  against [`deny.toml`](deny.toml).

## Tests

- About one test per 100 lines of code, and one for every fault fixed, which
  fails without the fix.
- What tablets and a server do together is tested on whole ones: with the
  helpers of `crates/device/src/sync/trial.rs`, and by what its random worlds
  do. Something new that syncs becomes something the worlds do.
- A revision of the format that goes onto a tablet leaves a store in
  `crates/device/src/sync/older` before the next one is begun.

## Documentation

- **API documentation** lives in rustdoc comments. Every `pub` item is
  documented; the workspace warns on missing docs.
- **Guides** (the toolchain, hosting, the storage and wire format) live as
  Markdown in [`docs`](docs), versioned with the code. There is no wiki.
- **Where things are** is in the table of the [README](README.md#layout), and
  in the first lines of each module.

Documentation is for people working on the code: how to build, run, test, and
change it. Design rationale is not kept in the repository.
