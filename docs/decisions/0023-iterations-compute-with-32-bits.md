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
  iterations. Measured for the decision, with a check wherever the last one
  predicts the target: 4 or 5 checks instead of 15 to 20 on the turn. The
  iterations are the same, and a solve can end at another one. The review
  of the first build found solves that ended far later, so the schedule
  that was built is bounded and makes 9 and 12 checks. See below.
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

- With the default options a solve checks at some of the multiples of 10
  iterations. It checks at its start. After a check at iteration `t` that
  finds an exploitability `e`, the next check is
  - 10 iterations later, if `e` is at most two and a half times the target;
  - else half the way to `t * sqrt(e / target)`, the iteration at which the
    target is reached if the exploitability falls with the square of the
    iterations, rounded up to a multiple of 10;
  - and never more than `t` iterations later.

  `t` counts from the start of the solve or from the last lock or unlock of
  a decision.
- `SolveOptions::with_check_interval` keeps the check at every multiple of
  an interval.
- **What the schedule promises against a check every 10 iterations.** A
  solve never ends earlier. It ends at the same iteration if the
  exploitability falls no faster than with the square of the iterations.
  However fast it falls, the solve ends less than twice as late if the
  exploitability stays at or below the target once it is there. There is no
  bound for an exploitability that is at or below the target at one multiple
  of 10 iterations and above it again at the next. Tests hold the first two
  statements on curves.
- **Why not the whole way to the prediction.** The first build went there
  and counted all iterations of the solver. After a lock it ran hundreds of
  iterations past the target, and toward tight targets on small games it
  ended up to twice as late, or at the iteration limit. Half the way, the
  cap and the count from the lock bound this. With checks 10 iterations
  apart only within twice the target, 1 of 312 solves of the 64-bit solver
  still ended 100 iterations late, at 1,160 for 1,060: its exploitability
  went up and down between one and two and a half times the target. So the
  checks are 10 iterations apart within two and a half times the target.
- The key of a live solve states the schedule, because the two can end at
  different iterations. The key of the default options changed.
- A solve that the caller stops and continues ends where a solve without
  the stop ends. A solve in steps, with a higher iteration limit for every
  call, ends where a single call ends or at an earlier limit.
- The two solves of a safe re-solve take turns and still check every 10
  iterations.

### The version that stored data records

- `reisko-postflop` has a revision of its results, `RESULTS_REVISION`. Every
  change that alters what a solve gives raises it: a strategy, a value, an
  exploitability or the iteration at which some solve ends.
- A pack, its report and a work directory record the version of the tool
  and the revision, such as `0.1.0+results.3`. `verify` solves a flop again
  only with the solver that the pack records, and `resume` finishes a job
  only with the solver that started it.
- The three steps of this decision raised the revision to 1, 2 and 3: the
  predicted checks, the sums of the folds and the 32 bits. A pack of
  `0.1.0` is a pack of another solver.
- The version of the workspace is left to the release tooling. The revision
  is a constant of the solver, and a test beside the pinned digests of
  `tests/pinned.rs` states the revision that the digests belong to.

### Consequences

- Good: the turn of the reference game to 0.5 percent takes 6.8 s of
  processor time on one thread instead of 11.7 s, with the same 140
  iterations: a factor of 1.4 above its goal instead of 2.3. By the clock of
  the busy machine it took 7.4 s instead of 12.4 s. An iteration takes 44 ms
  instead of 73 ms, and a solve makes 9 checks of 70 ms instead of 15. The
  river of the reference game takes 0.053 s instead of 0.095 s, and the flop
  without raises 158 s on four busy cores instead of 253 s. The
  [benchmarks](../BENCHMARKS.md#32-bits-sums-of-folds-and-predicted-checks)
  have the conditions.
- Bad: the predicted checks save less than the measurement for the decision
  found. The bounded schedule leaves out 6 of the 15 checks of the turn,
  0.4 s. The schedule of the measurement left out 11.
- Good: the working memory of an iteration is half as large. It was small
  before: the peak memory of a solve is its stored values.
- Bad: **results differ from those of earlier versions.** Measured on the
  turn of the reference game after 140 iterations, against the solver
  before, on the same game: the exploitability is 0.480 percent of the pot for
  0.494. The frequency of an action that a hand takes with a weight of 0.01
  or more moves by 0.012 on average and by 0.77 at most, and on the turn
  itself by 0.06 at most. Where almost no reach arrives a frequency moves by
  up to 0.995. The value of a hand moves by 5.05 chips at most, and by 4.30
  among the hands with a weight of 0.01 or more. Ten more iterations of the
  solver before move a frequency by 0.006 on average, by 0.32 at most with
  that weight and by 0.66 without it, and a value by 9.9 chips. So on
  average a frequency moves about twice as far as ten more iterations move
  it. On the river of the reference game after 240 iterations the
  exploitability is 0.300 percent for 0.293, and a frequency moves by 0.004
  on average and by 0.19 at most.
- Bad: **single numbers of stored data move much further at decisions that
  are rarely reached.** Measured on the packs of `docs/jobs/example.json`
  from both solvers, on the flop that both solve in 90 iterations: a
  frequency moves by 0.207 and the value of an action by 24.5 chips of a pot
  of 100. Both are at the decision after a check and an all-in, which every
  hand takes with a frequency of 0.0001 to 0.0011. At the other decisions of
  that flop a frequency moves by 0.030 at most. Both packs meet their target
  of 0.3 percent of the pot.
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
  | 40 iterations, exploitability 1.18 chips | 0.3 percent | +0.251 and +0.246 | -0.229 and -0.539 |
  | 40 iterations, exploitability 1.18 chips | 0.002 percent | -0.149 and -0.074 | -0.526 and -0.600 |
  | Default target of a job, exploitability 0.22 chips | 0.3 percent | +0.546 and +0.350 | +0.218 and +0.147 |
  | Default target of a job, exploitability 0.22 chips | 0.002 percent | -0.008 and -0.010 | -0.100 and +0.108 |

  What the record concludes from its table holds for these numbers too.
- Bad: a solve with predicted checks can end later than with a check every
  10 iterations: by less than twice if the exploitability stays at or below
  the target once it is there, and without a bound if it does not. Measured
  with this solver on 19 games, 7 of them also after a lock, to targets from
  1 percent to 0.0001 percent of the pot: the rule, applied to the
  exploitability of 311 solves at every multiple of 10 iterations, ends
  every one where a check every 10 iterations ends it. 156 of them were
  also run in the solver with both schedules, and end at the same
  iteration. The
  [benchmarks](../BENCHMARKS.md#checks-of-the-exploitability) have the
  games.
- Bad: **32 bits put a floor under the exploitability of a solve.** 32
  bits carry 7 digits. A value of a hand is a sum over hundreds of hands of
  products of chips and reach, and the regret of an action is a difference
  of two such values. Measured against the solver before on 19 games: on a
  turn on four spades with 14 and 10 hands the exploitability is lowest
  after 8,240 iterations, at 0.00019 percent of the pot, and rises to
  0.00034 percent after 20,000, where 64 bits are at 0.000055 percent. A
  river with 96 and 85 hands is at 0.00004 percent after 20,000 iterations
  with 32 bits and at 0.00003 with 64. Of 198 targets from 1 percent to
  0.002 percent that 64 bits reach within the limits of these games, 32
  bits reach 197. Where both take 100 iterations or more, 32 bits take 0.70
  to 1.50 times the iterations, and as many in the median. The one target
  that is left is 0.002 percent on a turn with about 100 hands a player,
  where 64 bits take 2,980 of 3,000 iterations. To 0.1
  percent of the pot the turn of the reference game needs the same 380
  iterations as before, and after 1,000 iterations the river is at 0.034
  percent with both. **A solve to a target below the floor of its game runs
  to its iteration limit and reports `converged: false`. Nothing else tells
  the caller.** The [benchmarks](../BENCHMARKS.md#where-32-bits-stop) have
  the table.
- Bad: a reach below the smallest 32-bit number counts as no reach in an
  iteration: a hand whose weight is more than 44 powers of ten below the
  largest weight of its range, or a product of such small shares. Such a hand still
  has its exact value in the best response.
- Not measured: the time of a solve with compact storage, an idle machine,
  and processors other than the one of the benchmarks page.
