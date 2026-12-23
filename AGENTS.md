# AGENTS.md

Guidance for contributors and coding agents working in this repository.

## Project overview

Reisko GTO Solver is a No-Limit Hold'em poker solver library and command-line
tool written in Rust. It computes push/fold, preflop and heads-up postflop
strategies and reports the exploitability of every solution.

The product requirements document, [docs/PRD.md](docs/PRD.md), is the source of
truth for scope, architecture and build order.

## Layout

- `docs/`: the PRD and other project documentation.
- `crates/`: one directory per crate, named `reisko-<part>`. A crate is added
  when it gets real code. There are no placeholder crates.
- `fuzz/`: fuzz targets for parsers and file formats.
- `.github/`: issue forms, the pull request template and workflows.

## Commands

Run these from the repository root. All of them must pass before a pull request
is opened.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo nextest run --workspace --all-features
cargo test --workspace --doc --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features
cargo deny check
typos
```

Build with `cargo build --workspace`. The toolchain version is pinned in
`rust-toolchain.toml`.

The fuzz targets in `fuzz/` form their own workspace and need a nightly
toolchain and `cargo-fuzz`. Run one with
`cargo +nightly fuzz run range_notation`.

## Code conventions

- Rust edition 2024 on the stable toolchain. No `unsafe` code.
- Lints come from `[workspace.lints]`. Every crate sets
  `[lints] workspace = true`. Do not weaken a lint or a check to make it pass.
  An `#[allow]` needs a comment that justifies it.
- Errors are typed with `thiserror`. Library code does not panic on input and
  does not use `unwrap` or `expect` outside tests.
- Core crates are pure: no file, network or clock access. I/O lives in the
  command-line and storage crates.
- Results are deterministic. The same input and settings give the same output
  on any machine. Randomness is seeded.
- Every public item is documented. Examples compile as doctests. Each library
  crate has crate-level documentation with an example.
- Public APIs follow the Rust API Guidelines.
- Dependencies are few, maintained and under permissive licenses. Justify each
  new dependency in the pull request.
- Text is written in US English with short sentences and plain hyphens. Claims
  about speed or accuracy are backed by a test or a benchmark.

## Testing

- Every rule and algorithm has fixture tests.
- Invariants have property tests with `proptest`: strategies sum to one, chips
  are conserved, results are symmetric and reproducible.
- Use exact references where they exist: the exhaustive evaluator check,
  brute-force equity, closed-form games and best-response exploitability.
- Parsers and file formats get fuzz targets in `fuzz/`.
- Benchmarks use `criterion` in `benches/`. Numbers in the documentation come
  from these benchmarks and state the hardware.
- Snapshot tests pin outputs that stored data depends on. Do not update a
  snapshot without explaining why the output changed.

## Practical notes

- Clippy also checks tests and benchmarks. `unwrap` and `expect` are allowed
  only inside `#[test]` functions and `#[cfg(test)]` modules. Helper functions
  in `tests/` and `benches/` must do without them.
- Helpers shared by integration tests live in `tests/common/mod.rs`, with
  `pub(crate)` items and `#![allow(dead_code)]`.
- A crate with criterion benchmarks sets `bench = false` under `[lib]`, and
  each benchmark file starts with `#![allow(missing_docs)]`.
- An `#[allow]` or `#[expect]` carries a reason. Prefer `#[expect]`.
- Public documentation must not link to private items. Put a definition that
  users need on a public item.
- Errors keep only a bounded part of rejected input.
- A new dependency goes into `[workspace.dependencies]`. Commit the changed
  `Cargo.lock` and run the cargo commands with `--locked` before pushing.
- A project term that `typos` flags goes into `_typos.toml` with a comment.
- Source files are ASCII. Write other characters as escapes.

## Security

- Never commit secrets, tokens, keys, credentials, `.env` files, personal data
  or local paths.
- No network access in core crates.
- Validate all input at every boundary: range notation, job files, packs and
  command-line arguments.
- Solves respect memory and time limits.
- Report vulnerabilities as described in [SECURITY.md](SECURITY.md), not in
  public issues.

## Commits and pull requests

- Work on a branch named `<type>/<issue>-<slug>`, for example
  `feat/12-hand-evaluator`. Never push to `main`.
- Commits follow Conventional Commits 1.0.0, for example
  `feat(eval): add seven-card evaluator`.
- Commit messages carry no trailers.
- One issue per pull request. The title is a Conventional Commit. The body has
  a summary, how the change was tested, and `Closes #N`.
- Keep pull requests small. Keep refactors separate from behavior changes.
- Pull requests are squash merged after the checks pass and the maintainer
  approves.
- Decisions that shape the architecture or the public API are recorded as
  decision records in `docs/decisions/`.
