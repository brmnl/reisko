---
status: accepted
date: 2026-12-23
---

# Core crates are pure and do no I/O

## Context and problem statement

The solver is meant to be embedded in applications and to give the same result
for the same input on any machine. Code that reads files, the network or the
clock is harder to embed, to test and to reproduce.

## Considered options

- Let every crate do the I/O it needs.
- Keep the core crates pure and put all I/O in a few outer crates.

## Decision outcome

The core crates are pure. They do not access files, the network or the clock.
This covers the cards, evaluator, ranges, tree, CFR, push/fold, postflop,
preflop and values crates. I/O lives in the command-line and storage crates.

### Consequences

- Good: results are deterministic and reproducible, and randomness is always
  seeded by the caller.
- Good: the core can be tested without fixtures on disk and embedded without
  side effects.
- Bad: time limits cannot read the clock inside a core crate. The caller
  supplies a cancellation signal or a deadline check.
- Bad: progress reporting and persistence need explicit interfaces between the
  core and the outer crates.
