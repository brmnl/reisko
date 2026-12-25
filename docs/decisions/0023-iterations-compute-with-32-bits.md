---
status: proposed
date: 2026-12-25
---

# An iteration of the postflop solver computes with 32 bits, and a solve predicts its checks

## Context and problem statement

The turn of the reference game has a goal of 5 seconds on one core of the
reference hardware, to 0.5 percent of the pot
([decision record 0021](0021-speed-targets-refer-to-a-reference-game.md)).
After one iteration was made cheaper without a change of its results, the
solve took 10.8 seconds
([issue 52](https://github.com/brmnl/reisko/issues/52)). What was left of
the savings that keep every bit was small. The question was which changes of
the results or of the stopping rules are worth their speed
([issue 196](https://github.com/brmnl/reisko/issues/196)).

Every option was built in a scratch branch and measured on the turn and the
river of the reference game: the time, the iterations to 0.5, 0.3 and 0.1
percent of the pot, and how far strategies and values move against the
solver before.

## Considered options

- **No scaling of reach that is not read.** At a decision of the player the
  reach of the player's hands was scaled for every action, also for a fold
  and a showdown, which never read it. Keeps every bit. Measured: 2 percent
  in the scratch branch, and nothing that can be told from the noise in the
  final build.
- **The sums of a fold from the visits around it.** A fold pays every hand
  the same against every hand of the other player, so its value is its
  payoff times the reach that the hand faces. On a board of five cards the
  sweep of a showdown and the decision above a fold have this reach
  already. Measured alone: 12 percent. Results move in their last bits.
- **Working values of an iteration in 32 bits**, with the strategies of
  eight hands at a time. Measured with the two options above: 36 percent.
  Results move.
- **Predicted checks of the exploitability** in place of a check every 10
  iterations. Measured: 4 or 5 checks instead of 15 to 20 on the turn.
  The iterations are the same, and a solve can end at another one.
- **Hands of low weight left out of a live solve.** Measured: 10 percent at
  a threshold of 0.01. It changes what a live solve returns for these
  hands.
- **A stronger discount of early iterations**, a gamma of 3. Measured: 10
  to 20 fewer iterations to 0.5 and to 0.3 percent. It changes the default
  discount.
- **Both players in one walk**, with simultaneous updates. Measured: the
  river needs 1,240 iterations instead of 240.
- **A build for the processor of the machine.** Measured: 3 to 5 percent
  with 32-bit values, nothing with 64 bits. The binary would not run
  everywhere.

## Decision outcome

Chosen by the maintainer: the first four options together. Not chosen: the
hands of low weight and the stronger discount, which change what a solve
means and not only how it is computed. The last two options were dropped by
their measurements.

### What an iteration computes with

- The reach, the values and the strategies of an iteration are 32-bit
  numbers. The stored regrets and strategy sums were 32 bits before and stay
  so.
- **The best response and the exploitability stay in 64 bits.** They are
  computed from the stored strategy sums by a walk of its own. What a solve
  reports of its accuracy does not depend on the rounding of an iteration.
- The promise of
  [decision record 0015](0015-arithmetic-that-is-the-same-on-every-platform.md)
  holds. An iteration uses additions, subtractions, multiplications,
  divisions and comparisons of 32-bit numbers in a fixed order, and the
  prediction of a check adds one square root of a 64-bit number. No fused
  multiplication and addition, and no option of the compiler that reorders
  arithmetic. The strategies of eight hands at a time are the same
  operations per hand as before.
- The weight of an accumulated regret is the regret if it is above 0, by a
  comparison. A regret of minus zero then weighs zero on every machine.

### Sums that nearly cancel

The reach that a hand faces is a difference of sums. Where nearly all of the
other player's reach is on hands that share a card with the hand, the sums
cancel and what is left can be rounding. Below a share of the total reach,
the hands are counted one by one instead. With 64 bits this share is a
billionth.

With 32 bits it is a thousandth. Measured on ranges of 1,081 hands with
reach of many shapes: the difference of the sums was off by up to 9
millionths of the total. A threshold of a hundred thousandth, just above
that, lets through a reach that is wrong by 22 percent. With a thousandth no
reach was off by more than a part in a thousand. Without a threshold, a hand
that can meet no hand of the other player gets a reach of pure rounding, and
because regrets are compared with each other, however small they are, the
hand then plays by that rounding. Tests hold each of these three statements.

The larger threshold costs nothing that was measured: on the turn of the
reference game 3 of 1,000 hands of a showdown are counted one by one, almost
all because they meet no reach at all, and the share and the time of an
iteration are the same for every threshold from zero to a thousandth.

### When the exploitability is checked

- With the default options a solve checks at its start, after 10
  iterations, and then where the last check predicts the target: after a
  check at iteration `t` that finds an exploitability `e`, at
  `t * sqrt(e / target)`, rounded up to a multiple of 10 and at least 10
  iterations later. The rule assumes that the exploitability falls no faster
  than with the square of the iterations.
- `SolveOptions::with_check_interval` keeps the check at every multiple of
  an interval.
- The key of a live solve states the schedule, because the two can end at
  different iterations. The key of the default options changed.
- A solve that the caller stops and continues ends where a solve without
  the stop ends. A solve in steps, with a higher iteration limit for every
  call, ends where a single call ends or at an earlier limit.
- The two solves of a safe re-solve take turns and still check every 10
  iterations.

### Consequences

- Good: the turn of the reference game to 0.5 percent takes 7.1 s on one
  thread instead of 11.9 s, with the same 140 iterations: a factor of 1.4
  above its goal instead of 2.4. An iteration takes 48 ms instead of 76 ms,
  and a solve makes 4 checks of 70 ms instead of 15. The river of the
  reference game takes 0.054 s instead of 0.095 s, and the flop without
  raises 127 s on four busy cores instead of 206 s. The
  [benchmarks](../BENCHMARKS.md#32-bits-sums-of-folds-and-predicted-checks)
  have the conditions.
- Good: the working memory of an iteration is half as large. It was small
  before: the peak memory of a solve is its stored values.
- Bad: **results differ from those of earlier versions.** Measured on the
  turn of the reference game after 140 iterations, against the solver
  before, on the same game: the exploitability is 0.480 percent of the pot for
  0.494. The frequency of an action that a hand takes with a weight of 0.01
  or more moves by 0.012 on average and by 0.77 at most, and on the turn
  itself by 0.06 at most. The value of a hand moves by 4.3 chips at most.
  Ten more iterations of the solver before move a frequency by 0.006 on
  average and by 0.32 at most, and a value by 9.9 chips. So a frequency
  moves about twice as far as ten more iterations move it. On the river of
  the reference game after 240 iterations the exploitability is 0.300
  percent for 0.293, and a frequency moves by 0.004 on average and by 0.19
  at most.
- Bad: the pinned results of `reisko-postflop` and the stored turn ranges of
  the reference game were set anew, twice: once for the sums of the folds
  and once for the 32 bits. The river of the reference game needs 250
  iterations to 0.3 percent instead of 240, and the river with the default
  tree 300 instead of 310. The turn needs 140 and 190 as before.
- Bad: the numbers of
  [decision record 0020](0020-values-for-safe-re-solving-are-a-setting-of-the-job.md)
  are those of the solver of its day. Measured again with this solver, what
  the other player wins more than against the stored solution, in chips:


  | Stored solution of the flop | Target of the solves of the turn | Safe re-solve | Solve from ranges |
  |---|---|---|---|
  | 40 iterations, exploitability 1.18 chips | 0.3 percent | +0.251 and +0.246 | -0.231 and -0.536 |
  | 40 iterations, exploitability 1.18 chips | 0.002 percent | -0.149 and -0.074 | -0.527 and -0.600 |
  | Default target of a job, exploitability 0.22 chips | 0.3 percent | +0.546 and +0.350 | +0.217 and +0.147 |
  | Default target of a job, exploitability 0.22 chips | 0.002 percent | -0.008 and -0.010 | -0.099 and +0.107 |

  What the record concludes from its table holds for these numbers too.
- Bad: a solve with predicted checks can end later than with a check every
  10 iterations, when the exploitability falls faster than the rule
  assumes. Measured on twelve games with the solver before this decision,
  74 solves to targets from 0.5 to 0.01 percent: none of the three games
  with the ranges of the reference game ended later. Of 40 solves of eight smaller games to 0.1
  percent or tighter, 15 ended later, by 10 to 60 iterations, the worst at
  480 iterations for 420. To 0.5 and 0.3 percent, 1 of 24 solves ended 10
  iterations later. A fourth root in place of the square root ended late in
  1 of the 74 solves and needs about twice the checks.
- Bad: 32 bits carry 7 digits. A value of a hand is a sum over hundreds of
  hands of products of chips and reach, and the regret of an action is a
  difference of two such values. To 0.1 percent of the pot the turn of the
  reference game needs the same 380 iterations as before, and after 1,000
  iterations the river is at 0.034 percent with both. An accuracy below
  0.03 percent was not measured.
- Bad: a reach below the smallest 32-bit number counts as no reach in an
  iteration: a hand whose weight is more than 44 powers of ten below the
  largest weight of its range, or a product of such small shares. Such a hand still
  has its exact value in the best response.
- Not measured: four threads, compact storage, a flop in time, and
  processors other than the one of the benchmarks page.
