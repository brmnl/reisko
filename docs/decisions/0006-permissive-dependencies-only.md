---
status: accepted
date: 2026-12-23
---

# Dependencies use permissive licenses only

## Context and problem statement

The library is meant to be embedded in applications, including closed and
commercial ones. A dependency under a copyleft license would impose that
license's terms on those applications.

## Considered options

- Accept any open-source dependency.
- Accept only dependencies under permissive licenses.

## Decision outcome

Dependencies use permissive licenses only. Copyleft dependencies are not
accepted. The allowed licenses are listed in `deny.toml`, and `cargo deny
check` enforces the list in CI. crates.io is the only allowed source.

### Consequences

- Good: applications can embed the library without license conflicts.
- Good: a new license in the dependency tree fails CI and is reviewed before
  it is allowed.
- Bad: some libraries cannot be used, and their functionality has to be
  written or found elsewhere.
- Each new dependency is justified in the pull request that adds it.
