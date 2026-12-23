---
status: accepted
date: 2026-12-23
---

# The generic CFR engine and the postflop solver are separate crates

## Context and problem statement

The project needs two kinds of solver code. One solves any small two-player
zero-sum game, state by state, and is checked against games with known
solutions such as Kuhn poker and Leduc hold'em. The other solves hold'em
subgames on whole ranges at once, with card removal, and has to be fast.

The product requirements document placed both in `reisko-cfr`, which would
then depend on the tree, evaluator and range crates.

## Considered options

- One crate, `reisko-cfr`, for the generic engine and the range solver.
- `reisko-cfr` for the generic engine, and `reisko-postflop` for the solver on
  ranges.

## Decision outcome

`reisko-cfr` holds the generic engine: the game interface, Discounted CFR,
the exact best response and the discounting scheme. It depends on no other
crate of the workspace.

`reisko-postflop` holds the solver on ranges. It walks a betting tree from
`reisko-tree`, evaluates hands with `reisko-eval`, and takes the discounting
scheme from `reisko-cfr`.

The tests of `reisko-postflop` write small subgames out as games of the
generic engine and require both solvers to agree on value and
exploitability.

### Consequences

- Good: the generic engine stays small and easy to check, and it serves as an
  independent reference for the fast solver.
- Good: `reisko-cfr` and `reisko-tree` have no dependencies inside the
  workspace.
- Bad: there are two implementations of CFR to maintain.
- The dependency table of the product requirements document is updated.
