---
status: accepted
date: 2026-12-23
---

# One interface supplies position values to all solvers

## Context and problem statement

Several parts of the project stop solving at an edge and need a value for the
position beyond it: the preflop solver at the flop, live subgame solving, and
depth-limited solves. The source of these values differs by situation and may
change over time.

## Considered options

- Let each solver compute or load leaf values in its own way.
- Define one interface that answers "what is this position worth for each
  hand" and let solvers depend only on it.

## Decision outcome

One interface supplies position values. The preflop solver, live subgame
solving and depth-limited solves all use it. Two implementations ship: values
from a stored library, and a documented simple estimate based on showdown
equity with stated adjustments.

### Consequences

- Good: value sources can be swapped without changing the solvers.
- Good: every result can state whether its leaves were solved or modeled.
- An implementation based on a trained neural network can be added later as a
  separate crate behind a feature flag. It is not part of the core and is never
  required.
- Bad: the interface must be general enough for all three users, which
  constrains its design early.
