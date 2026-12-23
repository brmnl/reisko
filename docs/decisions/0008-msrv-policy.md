---
status: accepted
date: 2026-12-23
---

# The MSRV is the current stable release minus two

## Context and problem statement

The project states the oldest Rust version it builds with, the minimum
supported Rust version (MSRV). A very recent MSRV forces users to update their
compiler often. An old MSRV keeps new language and library features out of the
code.

## Considered options

- The latest stable release.
- The latest stable release minus two minor versions.
- An older release, for example minus four.

## Decision outcome

The MSRV is the current stable release minus two minor versions. At adoption
this is Rust 1.98, with edition 2024. The MSRV is set in `rust-version` in the
workspace manifest.

The MSRV is raised only in a minor release, and each change is noted in the
changelog. CI builds and tests with the MSRV. Development and all other CI jobs
use the toolchain pinned in `rust-toolchain.toml`.

### Consequences

- Good: users have about twelve weeks to update their compiler before a new
  release can require it.
- Bad: features from the two newest Rust releases cannot be used until the
  MSRV moves.
- Bad: CI has one more job.
