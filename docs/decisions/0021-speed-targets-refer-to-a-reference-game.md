---
status: accepted
date: 2026-12-24
---

# The speed targets refer to a reference game

## Context and problem statement

The PRD set speed and memory targets for postflop subgames without naming a
game: a river subgame in under a second, a turn-and-river subgame in 1 to 5
seconds on one core, a flop subgame with two sizes in about a minute.

The first benchmarks measured the default tree on a single-raised pot of the
button against the big blind at 100 big blinds, with the ranges and the pot
of the flop on every street. The river met its target. The turn took about
4.6 minutes, a factor of 55 above its target, and the flop with raises
needed 52.9 GB. Tuning brings a small factor, not a factor of 55
([issue 74](https://github.com/brmnl/reisko/issues/74)).

The measured turn subgame is also not what a live solve of the turn sees. It
starts with the full ranges of the flop and the pot of the flop. After
betting on the flop the pot is larger, the stacks are shallower and the
ranges are narrower.

The question is what the targets refer to: which game, which accuracy and
which hardware.

## Considered options

- Keep the targets and define a smaller reference game: one raise per
  street, and a turn subgame as it is after betting on the flop.
- Loosen the accuracy of live solves. The PRD already names 0.5 percent of
  the pot for them. On the turn subgame with the default tree this saves a
  quarter of the iterations, which is not enough on its own.
- Change the targets to what the measured hardware reaches, and state the
  hardware.
- Reduce the default tree, so that every default solve is smaller. This
  changes the PRD default of two sizes plus the all-in per decision.
- Generate libraries with a detailed flop and a coarse turn and river, and
  keep the default tree for single solves.

## Decision outcome

Chosen options: the first together with the third. The targets refer to a
reference game, and the PRD states them for that game and for the hardware
of the benchmarks.

- The reference tree is the default tree with one raise per street instead
  of three. It keeps the bet sizes of 33 and 75 percent of the pot, the
  raise sizes of 50 and 100 percent of the pot and the all-in with its
  threshold. Both raise sizes still give a choice when there is one raise,
  and a tree that differs from the default in one setting is easy to state
  and to compare.
- The reference game is one hand: a single-raised pot of the button against
  the big blind at 100 big blinds on `Ks 7d 4c`, `3h`, `2s`.
- The button raised before the flop, so on the flop the button is the
  previous aggressor and the big blind checks first. The default tree has no
  donk bets. The subgames that were measured before did not name a previous
  aggressor, and the big blind could bet first.
- The turn of the reference game is what a live solve sees after the big
  blind checks, the button bets 33 percent of the pot and the big blind
  calls: a pot of 914 chips, 9,568 chips behind, and the ranges with which
  both players reach the turn.
- The ranges of the turn are derived, not made up. They are the weights at
  the turn in a solve of the flop of the reference game without raises to
  0.3 percent of the pot, rounded to the 16 bits of a pack. They are stored
  with the code. A test that is ignored by default solves the flop and
  compares.
- The river of the reference game keeps the pot and the ranges of the flop.
- The definition lives in one place, the module `reference` of
  `reisko-postflop`. The criterion benchmark `targets` and the command
  `reisko bench` take it from there.
- The subgames with the default tree stay as cases of the benchmark and of
  the command, under the names that they had. Their numbers stay on the
  benchmarks page, so that old and new can be compared.
- The hardware of the targets is the machine of the benchmarks page: a
  low-power processor with 4 cores and 16 GB of memory. The PRD names this
  class with every target.
- A target that the code misses stays in the PRD as a goal. The PRD and the
  benchmarks page state the measured number and the factor.
- The default tree and the default accuracies do not change.

### Consequences

- Good: a target names a game, an accuracy and a machine, so a measurement
  can meet or miss it.
- Good: the turn target refers to the subgame of a live solve, which is the
  case that has to be fast.
- Good: the benchmark and the command cannot drift apart, because they
  share one definition.
- Bad: the flop of the reference game does not fit into the memory of the
  reference hardware. With one raise per street it needs 15.4 GB. The flop
  that is measured has no raises, and the ranges of the turn come from that
  solve. Without raises the button bets almost every hand on the flop,
  because a bet cannot be raised. The ranges of the turn have the size of a
  real spot, but not the strategy of a flop with raises behind them.
- Bad: the line of the reference game is rare in the flop that was measured
  before, where the big blind can bet first and no bet can be raised. In a
  solve of that flop to 0.3 percent of the pot, the hands with which the big
  blind checks and then calls have a total weight of 1.5 of 437. This is
  why the flop of the reference game names the previous aggressor. The
  earlier numbers of the flop and the new ones are for different trees.
- Bad: `reisko-postflop` now depends on `reisko-ranges` for the notation of
  the ranges, and holds two data files with the ranges of the turn.
- Bad: the stored ranges depend on the solver. A change that alters the
  results of a solve makes the ignored test fail. The ranges are then
  renewed together with the measurements, and the benchmarks page says so.
- The river of the reference game is larger than the river of a live solve,
  which starts from narrower ranges. Its time is an upper bound for that
  case.
