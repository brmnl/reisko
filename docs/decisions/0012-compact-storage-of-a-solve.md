---
status: accepted
date: 2026-12-23
---

# Compact storage of a solve uses 16-bit floats and shares per hand

## Context and problem statement

A postflop solve stores an accumulated regret and a sum of the average
strategy for every action, hand and board of every decision. With two 32-bit
floats per entry, a flop subgame with wide ranges, two bet sizes and an
all-in needs 3 GB without raises, and the PRD asks for 2 GB. A storage mode
with 16 bits per number halves this. The question is how to round to 16 bits
without losing the accuracy of a solve.

## Considered options

Each option was built and measured on a river subgame of the big blind
against the button with the default tree, which full storage solves to 0.3
percent of the pot in 310 iterations and to 0.05 percent in 940.

- **16-bit integers with one scale per decision and board.** The largest
  number of a decision sets the step for all its hands and actions. With
  deep stacks one line has regrets of thousands of chips, and the regrets
  that decide close choices are far below one step. Measured: the solve
  stays at 0.7 percent of the pot, also after 3,000 iterations.
- **16-bit floats for regrets and strategy sums, rounded to the nearest.**
  Every number keeps a precision of 0.1 percent of itself. A change that is
  smaller than that is always rounded away, and late in a solve most changes
  are. Measured: 0.3 percent is reached in 300 iterations, but the solve
  then gets worse, to 0.6 percent after 3,000.
- **The same with rounding that is right on average.** A number is rounded
  up or down with a probability that depends on where it lies between its
  neighbors. Measured: full ranges converge like full storage. A game with
  two hands stays at 0.17 percent, because the noise in a strategy sum is a
  fixed share of the sum, while the change per iteration shrinks.
- **16-bit floats for regrets, shares per hand for the average strategy.**
  The option that was chosen.

## Decision outcome

`Storage::Compact` stores:

- a regret as a 16-bit float: a sign, 6 bits for the exponent and 9 bits for
  the mantissa. A regret near zero keeps its relative precision, which is
  what regret matching needs;
- the average strategy of a hand as the share of each action in steps of
  1/65,535, with one 16-bit float per hand for the weight of the hand. The
  error of a share is absolute and small, and does not grow with the sum.

All numbers are rounded up or down so that the rounding is right on average.
The choice is a fixed function of the iteration and the place of the number,
so results stay reproducible on every machine and for every number of
threads. Hands that a suit symmetry maps to each other are rounded alike, so
suit isomorphism stays exact.

The discount of an iteration is now applied when the next iteration updates
the stored numbers of a decision, in both storage modes. A separate pass over
all numbers would round every compact number a second time. Strategies do
not change by this, because the pending factor is the same for all positive
regrets of a decision and for all its strategy sums.

Measured on the same river subgame: 320 iterations to 0.3 percent and 1,020
to 0.05 percent, against 310 and 940 with full storage. The game with two
hands reaches 0.1 percent. Memory is 58 percent of full storage for this
tree. One iteration takes about 1.8 times as long, because every number is
unpacked and packed.

### Consequences

- Good: a solve that does not fit with full storage can run, at 55 to 65
  percent of the memory depending on the number of actions per decision.
- Good: the accuracy of a solve is close to that of full storage, and the
  reported exploitability is exact for the strategy that is held.
- Bad: an iteration is slower, so compact storage is for solves that are
  short of memory, not the default.
- Bad: full storage gives slightly different numbers than before this
  change, at the level of rounding, because the discount is applied at
  another point.
