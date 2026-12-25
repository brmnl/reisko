# Benchmarks

This page states how the solvers perform against the targets of the
[product requirements document](PRD.md#15-non-functional-requirements), what
was measured, and where a target is missed.

The speed targets for postflop subgames refer to a reference game, which
this page defines. See
[decision record 0021](decisions/0021-speed-targets-refer-to-a-reference-game.md).

The command `reisko bench` runs the same postflop subgames and lookups in a
pack on any machine and states the machine. See
[the command-line tool](CLI.md#reisko-bench).

The numbers come from the criterion benchmarks in the repository and from
`reisko bench`. Run them with:

```sh
cargo bench -p reisko-postflop --bench targets
cargo bench -p reisko-pushfold
cargo bench -p reisko-preflop
cargo build --release -p reisko-cli
target/release/reisko bench --case reference-river --case reference-turn --threads 1
```

## Hardware and conditions

- Processor: Intel N95, 4 cores without hyper-threading. It is a low-power
  processor.
- Memory: 16 GB.
- Rust 1.100.1, release profile, default target features.
- The machine ran other work during all measurements. Every section states
  its date and the load average of the machine. With 4 cores, a load average
  above 4 means that a thread did not have a core for itself.
- Where a time is given as CPU time, it is the user time that the shell
  reports for the command. On one thread the CPU time is the better number.
  On four threads the wall time is an upper bound for this machine, and the
  CPU time divided by four is a lower bound.
- The number of iterations that a solve needs does not depend on the
  machine or on the load.

## Postflop solver

### The reference game

The reference game is one hand. The button raises before the flop and the
big blind calls: a single-raised pot at 100 big blinds, with a big blind of
100 chips. The pot on the flop is 550 chips with 9,750 chips behind. The big
blind is out of position. The flop is `Ks 7d 4c`, the turn `3h` and the
river `2s`.

The ranges on the flop are, in range notation:

- big blind: `22-99, A2s-A9s, K2s+, Q5s+, J7s+, T7s+, 96s+, 85s+, 75s+,
  64s+, 54s, A2o-AJo, K8o+, Q9o+, J9o+, T9o, 98o`
- button: `22+, A2s+, K2s+, Q4s+, J6s+, T6s+, 96s+, 85s+, 75s+, 64s+, 53s+,
  A2o+, K8o+, Q9o+, J9o+, T8o+, 98o`

The reference tree is the default tree with one raise per street instead of
three:

- bets of 33 and 75 percent of the pot,
- raises of 50 and 100 percent of the pot,
- the all-in as an extra size at every decision, with the default all-in
  threshold of 0.67,
- one raise per street,
- no donk bets, which is the default.

The sizes are those of the default tree. Both raise sizes still give a
choice when there is one raise, and a tree that differs from the default in
one setting is easy to state and to compare.

The button raised before the flop. So on the flop the button is the previous
aggressor and the big blind checks first.

| Case of `reisko bench` | Board | Tree | Nodes | Pot | Behind | Hands | Total weight | Memory of the stored values |
|---|---|---|---|---|---|---|---|---|
| `reference-river` | `Ks 7d 4c 3h 2s` | Reference | 57 | 550 | 9,750 | 422 and 511 | 422 and 511 | 0.2 MB |
| `reference-turn` | `Ks 7d 4c 3h` | Reference | 270 | 914 | 9,568 | 412 and 518 | 288.39 and 343.99 | 41.8 MB, or 24.8 MB with compact storage |
| `reference-flop` | `Ks 7d 4c` | Reference | 2,106 | 550 | 9,750 | 437 and 527 | 437 and 527 | 15.4 GB, or 9.2 GB with compact storage |
| `reference-flop-no-raises` | `Ks 7d 4c` | Reference without raises | 234 | 550 | 9,750 | 437 and 527 | 437 and 527 | 1.50 GB, or 0.90 GB with compact storage |

The hands and the weights are those of the big blind and of the button on
the board. A hand that a player always holds has the weight 1.

**The turn** is what a live solve of the turn sees. On the flop the big
blind checks, the button bets 182 chips, which is 33 percent of the pot, and
the big blind calls. The pot is then 914 chips with 9,568 chips behind, and
the button is the previous aggressor again.

The ranges of the turn are derived, not made up. The flop without raises,
`reference-flop-no-raises`, is solved to 0.3 percent of the pot, which takes
130 iterations. The ranges are the weights with which both players reach the
turn card `3h` after the line. Each weight is rounded to a multiple of
1/65,535, the precision with which a pack stores a frequency, and a hand
with a weight of 0 is left out. The big blind keeps 412 of its 429 hands
with a total weight of 288.39, which is 67 percent of its range. The button
keeps all 518 hands with a total weight of 343.99, which is 66 percent.

The ranges are stored in `crates/reisko-postflop/data`. The test
`the_stored_turn_ranges_come_from_the_flop_solve` of `reisko-postflop`
solves the flop and compares. It is ignored by default, because it needs
1.5 GB and minutes:

```sh
cargo test --release -p reisko-postflop --lib -- --ignored
```

The same solve reaches 0.5 percent of the pot after 100 iterations, which
the test pins too.

The ranges were renewed on 2026-12-25, when the results of the solver
changed, see
[32 bits, sums of folds and predicted checks](#32-bits-sums-of-folds-and-predicted-checks).
A solve that is rounded differently takes another path, and the weights of
the flop solve with it: the same hands, 106 of 412 and 486 of 518 weights
other than before, by 1,200 and 576 units of 1/65,535 at most and by 53 and
72 units on average. With the new ranges the turn needs the same 140 and 190
iterations. The times of the sections before that one were measured with the
ranges before.

**The flop** of the reference game needs 15.4 GB with the reference tree,
which the machine of this page does not have. It was not run. The flop that
is measured, and that the ranges of the turn come from, has the same tree
without raises. The line of the turn has no raise, so both trees have it.
Without raises a bet cannot be raised, and the button bets almost every
hand. A probe outside the benchmarks showed that it checks 0.2 percent of
its range in the solve.

**The river** keeps the pot and the ranges of the flop, and either player
can bet first. It is larger than the river of a live solve, which starts
from narrower ranges, so its time is an upper bound for that case.

The definition is in code in one place, the module `reference` of
`reisko-postflop`. The criterion benchmark `targets` and `reisko bench` take
it from there, and tests pin the nodes, the hands, the pot, the chips behind
and the memory of every subgame.

### Results for the reference game

The times of this section were measured before the iterations were made
cheaper. [Cheaper iterations](#cheaper-iterations) has the times after that
change, with the same iterations and stored values.
[32 bits, sums of folds and predicted checks](#32-bits-sums-of-folds-and-predicted-checks)
has the times of today. With the solver of today the river needs 250
iterations to 0.3 percent, not 240.

Measured on 2026-12-24. The machine ran other work with a load average of 5
to 15 on its 4 cores. The solves to a target are from `reisko bench` with
`--threads` and `--target`, for example:

```sh
target/release/reisko bench --case reference-turn --threads 1 --target 0.005
target/release/reisko bench --case reference-flop-no-raises --threads 4 --memory-limit 2GiB
```

The times of one iteration and the river solves are from the criterion
benchmark `targets`. For these times the exploitability was checked every 10
iterations with an exact best response, and the time of a solve includes the
checks. Today a solve predicts its checks and makes 9 to 16 of them where
these solves made 15 to 32.

| Subgame | Iterations to 0.5 percent | Iterations to 0.3 percent | One iteration | Solve on one thread | Solve on four threads | Memory at the peak |
|---|---|---|---|---|---|---|
| `reference-river` | 180 | 240 | 0.6 ms | 0.11 s to 0.5 percent, 0.14 s to 0.3 percent | The same: threads share the work below a dealt card, and the river has none | 6 MB |
| `reference-turn` | 140 | 190 | 0.120 s on one thread, 0.101 s on four | 17.5 s to 0.5 percent with 16.8 s of CPU time, 26.8 s to 0.3 percent with 24.0 s of CPU time | 15.4 s to 0.5 percent with 19.8 s of CPU time, 28.0 s to 0.3 percent with 26.7 s of CPU time | 50 MB |
| `reference-flop-no-raises` | 100 | 130 | 3.5 s on four threads | Not run | 7.9 minutes to 0.3 percent with 11.5 minutes of CPU time | 1.54 GB |
| `reference-flop` | Not run | Not run | Not run | Not run | Not run | 15.4 GB of stored values |

- The river solves and the times of one iteration are from criterion at a
  load average of 10 to 15. Three runs of `reisko bench` at a load average
  of 10 took 0.16 to 0.20 s for the river to 0.3 percent and 0.13 to 0.19 s
  to 0.5 percent.
- The turn solves ran at a load average of 5 to 8. Three more runs to 0.5
  percent at a load average of 8 to 11 took 28.2 to 29.7 s on one thread and
  21.1 to 25.1 s on four. Their CPU time was 18.7 to 19.0 s on one thread
  and 19.6 to 19.7 s on four, so the CPU time is the steadier number.
- The flop solve ran at a load average of 11 to 14, where its four threads
  got the CPU time of 1.4 cores. Its 11.5 minutes of CPU time are at best
  2.9 minutes on four idle cores. The solve to 0.5 percent was not timed. It
  runs 100 of the 130 iterations.
- With compact storage one iteration of the turn takes 0.278 s on one thread
  instead of 0.120 s. The turn needs 41.8 MB of stored values, so compact
  storage does not matter for it.
- The iterations are pinned by tests of `reisko-postflop`: for the river in
  the default test run, for the turn and for the flop in tests that are
  ignored by default. The test of the turn runs with
  `cargo test --release -p reisko-postflop --test reference -- --ignored`.

### Cheaper iterations

One iteration was made cheaper without a change of its results
([issue 52](https://github.com/brmnl/reisko/issues/52)). A solve gives the
same strategies, values, exploitability and number of iterations as before,
to the last bit, on any number of threads. Tests of `reisko-postflop` pin a
digest of the bits of the results of small solves.

Measured on 2026-12-24 on the machine of this page. The build before the
change and the build after it ran in turns, so both saw the same other work.
A number is the best of three runs, of five runs for the river, unless the
table says otherwise. The CPU time is the user time that the shell reports
for `reisko bench`.

| Case of `reisko bench` | Before | After | Load average |
|---|---|---|---|
| `reference-river` to 0.3 percent, one thread | 0.157 s for the solve, 0.151 s of CPU time | 0.101 s for the solve, 0.098 s of CPU time | 10 |
| `reference-turn` to 0.5 percent, one thread | 18.3 s, with 17.3 s of CPU time | 10.8 s, with 10.7 s of CPU time | 8 to 10 |
| `reference-turn` to 0.3 percent, one thread, one run | 26.0 s, with 24.8 s of CPU time | 16.0 s, with 15.7 s of CPU time | 7 |
| `reference-turn` to 0.5 percent, four threads | 9.9 s, with 19.5 s of CPU time | 6.8 s, with 12.7 s of CPU time | 7 to 8 |
| `reference-turn` with `--quick`, one thread | 0.139 s per iteration, 0.113 s per check | 0.090 s per iteration, 0.069 s per check | 6 |
| `reference-flop-no-raises` with `--quick`, four threads | 2.12 s per iteration, 1.63 s per check, 15.2 s of CPU time for the run | 1.57 s per iteration, 1.12 s per check, 10.6 s of CPU time for the run | 6 to 7 |
| `reference-flop-no-raises` to 0.3 percent, four threads, one run | 274 s, with 701 s of CPU time | 200 s, with 475 s of CPU time | 5 to 8 |

A run with `--quick` times the first two iterations and one check of the
exploitability. The flop solve to 0.3 percent took 130 iterations both
times. The peak memory of the process grew by about 1 MiB: 47.9 MiB instead
of 47.1 MiB for the turn on one thread, and 48.8 MiB instead of 47.8 MiB on
four threads. For the flop it was 1.43 GiB both times.

The criterion benchmark `targets` ran at a load average of 5 to 7, first
with the build after the change and then with the build before it:

| Benchmark | Before | After |
|---|---|---|
| `reference_river/solve_to_0.3_percent/1_thread` | 143.0 ms | 95.9 ms |
| `reference_river/solve_to_0.5_percent/1_thread` | 105.7 ms | 69.0 ms |
| `reference_turn/1_iteration/1_thread` | 115.1 ms | 73.7 ms |
| `reference_turn/exploitability/1_thread` | 106.1 ms | 67.4 ms |
| `reference_turn/1_iteration/4_threads` | 67.7 ms | 48.4 ms |
| `reference_turn/1_iteration_compact/1_thread` | 220.6 ms | 184.9 ms |
| `reference_turn/exploitability_compact/1_thread` | 138.3 ms | 100.6 ms |

The saving per iteration:

- **River:** 33 percent. A solve to 0.3 percent of the pot runs 240
  iterations and 25 checks in 95.9 ms instead of 143.0 ms.
- **Turn:** 36 percent on one thread, 73.7 ms instead of 115.1 ms, and 29
  percent on four threads. A check of the exploitability takes 36 percent
  less.
- **Flop without raises:** 26 percent on four threads, 1.57 s instead of
  2.12 s for each of the first two iterations.
- With compact storage one iteration of the turn takes 16 percent less. The
  packing and unpacking of the stored numbers was not changed.

Where the time of one iteration of `reference-turn` goes on one thread, in
milliseconds. The numbers are from timers in a build outside the
repository. Each is the smallest of four runs of 20 iterations, with both
builds in turns at a load average of 6 to 8. The timers add about 4 ms to
an iteration: criterion measures 73.7 ms for the iteration after the
change.

| Part of an iteration | Before | After |
|---|---|---|
| Showdowns | 40.8 | 23.8 |
| Strategies from the stored regrets | 30.4 | 17.8 |
| Folds | 19.6 | 13.0 |
| Update of the regrets and the strategy sums | 11.1 | 8.8 |
| Reach of the hands after each action | 6.2 | 4.9 |
| Sum of the values of the actions | 5.2 | 4.3 |
| Dealing the river card | 1.1 | 1.0 |
| Rest: freeing memory, calls and the timers | 8.0 | 4.3 |
| Total | 122.5 | 78.0 |

An iteration computes the strategies of 8,374 decisions and the values of
7,968 showdowns and 7,026 folds, each for every hand of a player. Before
the change it made about 77,000 allocations with 381 MB in total, and about
102,000 with 480 MB with compact storage. On one thread it makes none now,
with either storage.

What changed:

- **Working memory.** A visit of a node takes its vectors from a stack of
  numbers that is allocated once for each thread: the strategy, the reach
  after an action, the values below every action and the result. The
  values of a walk for the exploitability come from such a stack too.
- **Showdowns.** The running sums of a sweep are written into reused
  memory. The sum of a card is read where the hand before with the card
  wrote it, so a second list of sums per card is not kept. The places of a
  trail are read without a check of the bounds.
- **Folds.** The sums per card come from one pass over the hands instead of
  one loop per card. They are the same sums, added in the same order.
- **Strategies.** The strategy of a decision with two to six actions is
  computed hand by hand, with the number of actions known to the compiler.
  The division of a hand then overlaps with the work on the next hands. A
  hand without a positive regret no longer costs a branch.
- **Updates.** The update of the regrets is compiled to vector code.
  Before, the discount factor of every stored regret was read from memory,
  one regret at a time.

One saving was left out, because it changes results in their last bits. A
fold and a showdown below the same decision of a player see the same reach
of the other player. The fold could take its sums from the sweep of the
showdown, which adds the same numbers in another order.

Compact storage unpacks the numbers of a decision into the working memory
of the visit, and changes them in memory that the store keeps. This took
the last allocations out of an iteration and no time. A program outside
the benchmarks set up the turn with compact storage and ran 30 iterations
with their checks: 6.40 s of CPU time with this step and 6.28 s without it,
best of three runs each at a load average of 9 to 11. With more than one
thread, threads are still started for the cards of every line that reaches
the first dealt card
([issue 55](https://github.com/brmnl/reisko/issues/55)).

### 32 bits, sums of folds and predicted checks

Three changes of 2026-12-25 make a solve faster
([issue 196](https://github.com/brmnl/reisko/issues/196),
[decision record 0023](decisions/0023-iterations-compute-with-32-bits.md)).
The first keeps every iteration as it was. The other two change the results
of a solve.

- **Predicted checks.** A solve checks its exploitability at the start,
  after 10 iterations, and then where the last check predicts the target:
  after a check at iteration `t` that finds an exploitability `e`, at
  `t * sqrt(e / target)`, rounded up to a multiple of 10 and at least 10
  iterations later. Before, it checked every 10 iterations. With it, the
  reach of a player is no longer scaled for a fold and a showdown, which
  never read it.
- **Sums of folds.** On a board of five cards a fold takes the sums of the
  other player's reach from the showdown beside it or from the decision
  above it, and needs no pass over the hands of its own. An iteration of the
  turn made 7,026 passes for folds before and makes 258.
- **32 bits.** The reach, the values and the strategies of an iteration are
  32-bit numbers, and the strategy of a decision is computed for eight hands
  at a time. The best response and the exploitability stay in 64 bits.

The checks of the solves of the reference game, as the iterations at which
they happen:

| Solve | Every 10 iterations | Predicted |
|---|---|---|
| `reference-river` to 0.5 percent | 19 checks, to 180 | 0, 10, 80, 160, 180 |
| `reference-river` to 0.3 percent | 26 checks, to 250 | 0, 10, 100, 220, 240, 250 |
| `reference-turn` to 0.5 percent | 15 checks, to 140 | 0, 10, 80, 140 |
| `reference-turn` to 0.3 percent | 20 checks, to 190 | 0, 10, 100, 180, 190 |

Measured on 2026-12-25 on the machine of this page, with `reisko bench`.
Four builds ran in turns: `main` before the changes, and the build after
each of them. A number is the best of five runs for the turn on one thread,
of seven for the rivers and of three for the rest. The processor time is the
user and system time that the shell reports for the whole `reisko bench`
process, with the setup of the subgame.

| Case of `reisko bench` | Before | Predicted checks | And sums of folds | And 32 bits | Load average |
|---|---|---|---|---|---|
| `reference-river` to 0.3 percent, one thread | 0.095 s, 240 iterations | 0.090 s | 0.078 s | 0.054 s, 250 iterations | 5 |
| `reference-river` to 0.5 percent, one thread | 0.072 s, 180 iterations | | | 0.040 s, 180 iterations | 5 |
| `reference-turn` to 0.5 percent, one thread | 11.90 s, with 11.86 s of processor time | 11.05 s, with 10.97 s | 9.73 s, with 9.73 s | 7.11 s, with 7.05 s | 4 to 5 |
| `reference-turn` to 0.3 percent, one thread | 16.01 s, with 15.96 s | | | 9.63 s, with 9.58 s | 4 to 5 |
| `reference-turn` to 0.5 percent, four threads | 9.82 s, with 13.27 s | | | 5.94 s, with 8.11 s | 5 to 7 |
| `reference-turn` with `--quick`, one thread | 91.2 ms per iteration, 72.6 ms per check | 89.8 and 71.8 ms | 81.3 and 71.9 ms | 62.4 and 69.9 ms | 7 |
| `river` to 0.3 percent, one thread | 0.468 s, 310 iterations | | | 0.248 s, 300 iterations | 5 |
| `reference-flop-no-raises` to 0.3 percent, four threads, one run | 206 s, with 479 s | | | 127 s, with 282 s | 7 to 8 |

- The turn of the reference game takes 7.1 s instead of 11.9 s, 40 percent
  less, on one thread and on four, and to both targets. It runs the same 140
  and 190 iterations.
- The single runs of the turn to 0.5 percent on one thread: 11.90 to 12.09
  s before, 11.05 to 11.13 s with predicted checks, 9.73 to 9.85 s with the
  sums of folds, and 7.11 to 7.17 s with 32 bits.
- The builds with the sums of folds and with 32 bits solve the turn with
  the ranges that were renewed for them, see
  [the reference game](#the-reference-game). On one and the same game, the
  turn with the ranges of `main`, a program outside the repository ran 30
  iterations with each build, smallest of five runs at a load average of 5
  to 6: 75.7 ms per iteration before, 76.3 ms with predicted checks, 68.0
  ms with the sums of folds and 48.4 ms with 32 bits. A check took 68 to 72
  ms with every build.
- So an iteration of the turn costs 36 percent less, and a check as much as
  before: about one and a half iterations now.
- A run with `--quick` times the first two iterations, in which every hand
  still plays every action.
- The flop without raises ran once with each of two builds, the new one
  first. Its 282 s of processor time are at best 71 s on four idle cores.
- The peak memory of the process did not change: 47.9 MiB for the turn on
  one thread before and 47.9 to 48.1 MiB after, 48.6 to 48.9 MiB on four
  threads with both, and 1.43 GiB for the flop both times.

How far the results of a solve move, on the same game with both solvers:
the turn of the reference game with the ranges of `main` after 140
iterations, and the river after 240. The weight of a frequency is the reach
of the hand times the share of the other player's range that arrives at the
node. As a scale, the first row of each game compares the solver before with
itself ten iterations later.

| | Exploitability | Iterations to 0.5, 0.3 and 0.1 percent | Largest change of a frequency with a weight of 0.01 or more | Mean change of a frequency by weight | Largest change of the value of a hand in chips, by player |
|---|---|---|---|---|---|
| Turn, before, 150 against 140 iterations | 0.439 percent | | 0.32 | 0.006 | 2.0 and 9.9 |
| Turn, before | 0.494 percent | 140, 190, 380 | | | |
| Turn, with the sums of folds | 0.494 percent | 140, 190, 380 | 0.57 | 0.005 | 0.8 and 2.0 |
| Turn, with 32 bits too | 0.480 percent | 140, 190, 380 | 0.77 | 0.012 | 2.2 and 4.3 |
| River, before, 250 against 240 iterations | 0.273 percent | | 0.05 | 0.003 | 3.4 and 1.8 |
| River, before | 0.293 percent | 180, 240, 490 | | | |
| River, with the sums of folds | 0.293 percent | 180, 240, 490 | below 0.0001 | below 0.000001 | 0.0001 and 0.0001 |
| River, with 32 bits too | 0.300 percent | 180, 250, 490 | 0.19 | 0.004 | 4.5 and 3.7 |

On average a frequency of the turn moves twice as far as ten more
iterations move it. The largest changes are single hands on single rivers.
On the turn itself no frequency with a weight of 0.01 or more moves by more
than 0.06. After 1,000 iterations the river is at 0.034 percent of the pot
with both solvers.

A solve with predicted checks can end later than with a check every 10
iterations, when its exploitability falls faster than the prediction
assumes. No solve of this page does. Measured with the solver before, on
twelve games and 74 solves to targets from 0.5 to 0.01 percent: none of the
16 solves of the three games with the ranges of the reference game ended
later. Of the 58 solves of nine smaller games, with 10 to about 200 hands a
player, 16 ended later, by 10 to 60 iterations: 1 of 18 to 0.5 or 0.3
percent, 2 of 8 to 0.1 percent and 13 of 32 to 0.05 percent or tighter. `SolveOptions::with_check_interval` keeps a
check every 10 iterations.

Not measured: compact storage, the criterion benchmark `targets`, an idle
machine, another processor, and an accuracy below 0.03 percent of the pot.

### Against the targets

The targets are those of
[section 15 of the PRD](PRD.md#15-non-functional-requirements). They refer
to the reference game and to the hardware of this page. A target that is
not met is a goal. The measured numbers are those of 2026-12-25, after the
iterations got 32 bits, the folds their sums from the tree and the solves
predicted checks. The numbers of the same runs before these changes are
beside them as "before", and those before the iterations were made cheaper
as "at first".

| Target of the PRD | Measured | Result |
|---|---|---|
| River subgame of the reference game, to 0.3 percent of the pot: under 1 s on one core | 0.05 s. Before: 0.10 s. At first: 0.14 s | Met |
| Turn-and-river subgame of the reference game, to 0.5 percent of the pot: under 5 s on one core | 7.1 s, with 7.1 s of CPU time. Before: 11.9 s, with 11.9 s of CPU time. At first: 17.5 s, with 16.8 s of CPU time | Missed by a factor of 1.4. Before: 2.4. At first: 3.5 |
| The same subgame: under 512 MB | 50 MB | Met |
| Flop subgame of the reference game without raises, to 0.3 percent of the pot: about a minute on 4 cores | 2.1 minutes on four busy cores. 4.7 minutes of CPU time, so at best 1.2 minutes on four idle cores. Before: 3.4 minutes in a run next to the new one, with 8.0 minutes of CPU time. At first: 7.9 minutes at a higher load, with 11.5 minutes of CPU time | Missed by a factor of 1.2 to 2.1. Before: 2 to 3.4. At first: 3 to 8 |
| The same subgame: under 2 GB | 1.54 GB | Met |
| Flop subgame of the reference game with its raise: no target on this hardware | Needs 15.4 GB of stored values. Not run | Does not fit |

To 0.3 percent of the pot, the accuracy of stored data, the turn subgame
takes 9.6 s on one thread. Before the changes of 2026-12-25 it took 16.0 s,
and before the iterations were made cheaper 26.8 s.

### What changed and why

The targets of the PRD named no game. The first measurements took the
default tree, the pot of the flop and the full ranges of the flop on every
street. That turn subgame is not what a live solve sees, and it missed its
target by a factor of 55. The maintainer decided that the targets refer to a
smaller reference game and to stated hardware
([issue 74](https://github.com/brmnl/reisko/issues/74),
[decision record 0021](decisions/0021-speed-targets-refer-to-a-reference-game.md)).
Three things changed:

- **One raise per street** instead of three.
- **The turn starts after betting on the flop.** The pot is 914 chips
  instead of 550, with 9,568 chips behind instead of 9,750. The ranges are
  those that reach the turn after a bet and a call, with total weights of
  288 and 344 hands instead of 429 and 518.
- **The big blind checks to the raiser.** The button is the previous
  aggressor on the flop and on the turn. Before, no player was, and the big
  blind could bet first.

Old against new on the same machine. The old subgames are the cases
`river`, `turn` and `flop` of `reisko bench`. Their river and their turn
were measured again on 2026-12-24, with `reisko bench` on one thread. The
solves of the flop are on four threads.

| | Default tree, pot and ranges of the flop | Reference game |
|---|---|---|
| River: nodes | 207 | 57 |
| River: iterations to 0.5 and to 0.3 percent | 210 and 310 | 180 and 240 |
| River: solve to 0.3 percent, three runs of `reisko bench` | 0.87 to 1.19 s | 0.16 to 0.20 s |
| Turn: pot and chips behind | 550 and 9,750 | 914 and 9,568 |
| Turn: hands, and their total weight | 429 and 518, weight 429 and 518 | 412 and 518, weight 288.39 and 343.99 |
| Turn: nodes | 1,716 | 270 |
| Turn: memory of the stored values | 268 MB | 41.8 MB |
| Turn: iterations to 0.5 and to 0.3 percent | 280 and 370 | 140 and 190 |
| Turn: solve to 0.5 percent | 4.1 minutes, with 3.7 minutes of CPU time | 17.5 s, with 16.8 s of CPU time |
| Turn: solve to 0.3 percent | 9.5 minutes, with 5.5 minutes of CPU time | 26.8 s, with 24.0 s of CPU time |
| Flop without raises: nodes | 459 | 234 |
| Flop without raises: memory of the stored values | 2.98 GB | 1.50 GB |
| Flop without raises: iterations to 0.3 percent | 190 | 130 |
| Flop without raises: solve to 0.3 percent | About 14 minutes on 2026-12-23, see below | 7.9 minutes, with 11.5 minutes of CPU time |
| Flop with raises: memory of the stored values | 52.9 GB with three raises, 26.2 GB with one | 15.4 GB |

The iterations and the times of this table are those of the solver of
2026-12-24. With the solver of today the two rivers need 210 and 300, and
180 and 250 iterations.

The river runs had a load average of 10. On 2026-12-23, with a load average
of 3 to 5, the river with the default tree took 0.64 s. The old turn solves
ran at a load average of 5 to 13, which is why their wall time is far above
their CPU time. In CPU time the turn of the reference game is 13 times
faster than the turn that was measured before.

The turn tree has 6.4 times fewer nodes. One raise instead of three gives a
factor of 2.9, from 1,716 to 591 nodes. The larger pot with less behind
gives 1.25, to 474 nodes. The check of the big blind gives 1.75, to 270
nodes. A test pins these numbers.

### What the gaps mean

- **A live solve of the turn takes about 7 seconds, not 1 to 5.** It runs
  140 iterations of 0.05 s and 4 checks of the exploitability of 0.07 s. On
  2026-12-24, after the iterations were made cheaper, it took about 11
  seconds, with iterations of 0.07 s and 15 checks
  ([issue 52](https://github.com/brmnl/reisko/issues/52)), and before that
  about 17 seconds. The reference game closed most of the gap, the cheaper
  iterations a part of the rest, and the 32 bits, the sums of the folds and
  the predicted checks another part
  ([issue 196](https://github.com/brmnl/reisko/issues/196)). What is left, a
  factor of 1.4, is the goal for further tuning. Two changes that were
  measured for issue 196 were not taken, because they change what a solve
  means: without the hands of a weight below 0.01 a solve took 10 percent
  less, and with a stronger discount of the early iterations it needed 130
  iterations instead of 140.
- **Four threads speed up a turn solve by less than a factor of two.** On
  2026-12-25 a solve to 0.5 percent took 5.9 s on four threads and 7.1 s on
  one, and used 8.1 s of CPU time instead of 7.1 s.
  After the iterations were made cheaper, on 2026-12-24, it took 6.8 s
  on four threads and 10.8 s on one, and used 12.7 s of CPU time instead of
  10.7 s. The first measurement, before that change and at a load average
  of 5 to 8, had found no gain: 15.4 s instead of 17.5 s to 0.5 percent, and
  28.0 s instead of 26.8 s to 0.3 percent. The build before the change was
  measured again at a load average of 7 and took 9.9 s on four threads. So
  the gain depends on what else the machine runs. An idle machine was not
  measured. The threads share the work below the first dealt card. In a
  turn subgame that is the river card: every line of the turn that reaches
  the river starts threads for the river cards, and the work below one
  river card is small. A probe outside the benchmarks, before the change,
  showed that with four threads 96 percent of the CPU time runs in these
  threads, but one after another: 30 iterations took 3.9 s for 4.0 s of CPU
  time, at a load average of 11. In a flop subgame the threads share the
  turn cards, with far more work each
  ([issue 55](https://github.com/brmnl/reisko/issues/55)).
- **The flop of the reference game does not fit.** With one raise per street
  it needs 15.4 GB for its stored values, on a machine with 16 GB. Compact
  storage brings it to 9.2 GB, but the tree has 9 times the nodes of the
  flop without raises, and compact storage takes more time per iteration.
  By its size a solve would take hours of CPU time. It was not run. The
  solver reports the memory before it allocates and refuses to start above
  a limit.
- **The flop without raises meets its memory target and misses its time
  target.** It needs 1.50 GB, or 0.90 GB with compact storage. To 0.3
  percent of the pot it took 2.1 minutes on four busy cores on 2026-12-25,
  at a load average of 7. Its 4.7 minutes of CPU time allow 1.2 minutes on
  four idle cores at best, which is still above the target. On 2026-12-24,
  after the iterations were made cheaper, it took 3.3 minutes with 7.9
  minutes of CPU time. Before that it took 4.6 minutes in a run next to
  that one, and 7.9 minutes at a load average of 11 to 14, with 11.7 and
  11.5 minutes of CPU time.
- **The ranges of the turn come from a flop without raises.** There a bet
  cannot be raised, and the button bets almost every hand, with one of its
  two sizes. The turn subgame has the size of a real spot. Its ranges are
  not those of a flop that was solved with raises.
- **The line of the reference game is rare in the flop that was measured
  before.** There the big blind can bet first and no bet can be raised. A
  probe outside the benchmarks solved that flop to 0.3 percent of the pot:
  the hands with which the big blind checks and then calls a bet of 182
  chips have a total weight of 1.5 of 437. This is why the flop of the
  reference game names the button as the previous aggressor.

### Measurements with the default tree

These are the measurements of 2026-12-23, before the reference game was
defined, with the targets as the PRD stated them then. The subgames are
still cases of `reisko bench` and of the criterion benchmark `targets`:
`river`, `turn` and `flop`.

The machine ran other work during the measurements, with a load average of
3 to 5 on its 4 cores. Times on one thread were checked against CPU time
and agree within 20 percent. Times on four threads are too high, because
the threads did not have four idle cores.

All three subgames are a single-raised pot between the button and the big
blind at 100 big blinds: a pot of 5.5 big blinds and 97.5 big blinds behind.
The ranges are those of the flop of the reference game: 422 to 437 hands for
the big blind and 511 to 527 for the button, depending on the board. No
player is the previous aggressor, so the big blind can bet first. The target
of every solve is an exploitability of 0.3 percent of the pot, checked every
10 iterations with an exact best response.

| Subgame | Tree | Iterations | Time | Memory |
|---|---|---|---|---|
| River, `Ks 7d 4c 3h 2s` | Default: two bet sizes, two raise sizes, all-in, three raises | 300 | 0.64 s on one thread | 1 MB |
| Turn, `Ks 7d 4c 3h` | Default | 370 | 0.68 s per iteration and 0.67 s per check on one thread: about 4.6 minutes | 268 MB of stored values, 274 MB at the peak |
| Flop, `Ks 7d 4c` | Two bet sizes and all-in, no raises | 190 | 3.9 s per iteration on four threads: about 14 minutes. 7.5 s of CPU time per iteration: about 26 minutes of CPU time | 2.98 GB of stored values, 3.01 GB at the peak |

The river solve was timed as a whole. The turn and flop times are the time
of one iteration and one check from criterion, multiplied by the counts.
With the solver of 2026-12-25 the river needs 300 iterations, which a test
pins.

#### Against the targets as they were

| Target of the PRD at that time | Measured | Result |
|---|---|---|
| River subgame: under 1 s on one core | 0.64 s | Met |
| Turn-and-river subgame: about 1 to 5 s on one core | About 4.6 minutes | Missed by a factor of about 55 |
| Turn-and-river subgame: under 512 MB | 274 MB | Met |
| Flop subgame, two sizes: about a minute on 4 to 8 cores | About 14 minutes on four busy cores. 26 minutes of CPU time, so at best about 7 minutes on four idle cores | Missed by a factor of 7 to 14 |
| Flop subgame, two sizes: under 2 GB | 3.0 GB without raises | Missed by a factor of 1.5 |

#### What the gaps meant

- **The flop with raises does not fit.** With the default tree, the flop
  subgame needs 52.9 GB for its stored values, and 26.2 GB with one raise
  per street. The solver reports this before it allocates and refuses to
  start above a limit. The flop row above uses a tree without raises for
  this reason.
- **Memory** is two 32-bit numbers for every action, hand and board of every
  decision. Storing 16-bit numbers would halve it
  ([issue 54](https://github.com/brmnl/reisko/issues/54)). Suit isomorphism
  already saves a factor of 1.6 on two-tone and paired flops and 3.5 on
  monotone flops. A rainbow flop of three ranks has no symmetry.
- **Time** per iteration is spent on about equal parts in the showdowns and
  folds at the end of every line and in the decisions. The solver is correct
  and deterministic, but not yet tuned: every visit of a node allocates its
  working memory ([issue 52](https://github.com/brmnl/reisko/issues/52)), and
  the work is not balanced between threads
  ([issue 55](https://github.com/brmnl/reisko/issues/55)).
- **The turn target assumed a smaller game than the one measured here.** The
  default tree of the turn subgame has 1,716 nodes, because stacks of 17
  times the pot allow three raises on both streets. With the measured 0.68 s
  per iteration, a solve in 5 s would have to stop after 7 iterations. Tuning
  can bring a small factor, not a factor of 55. Reaching the target needed a
  smaller tree, a looser accuracy or faster hardware. Which of them defines
  the target was an open decision
  ([issue 74](https://github.com/brmnl/reisko/issues/74)). It led to the
  reference game, see [what changed and why](#what-changed-and-why).

### Steps taken so far

These steps were measured on the subgames with the default tree. The step
after them is measured on the reference game, see
[cheaper iterations](#cheaper-iterations).

| Change | Effect, CPU time on one thread |
|---|---|
| Value and best response in one walk | A check of the exploitability takes 1.2 s instead of 2.2 s on the turn subgame |
| Showdowns prepared per board, folds summed per card | 300 river iterations take 0.64 s instead of 1.16 s. Five turn iterations take 4.0 s instead of 6.8 s |
| Skipping lines without reach of the other player | No gain on this tree. Not merged |

### Compact storage

`Storage::Compact` keeps regrets as 16-bit floats and the average strategy
as 16-bit shares. Measured by the pull request that added it, on the river
subgame with the default tree. The numbers of this section are from before
the iterations got 32 bits. Compact storage was not measured again:

| | Full storage | Compact storage |
|---|---|---|
| Iterations to 0.3 percent of the pot | 310 | 320 |
| Iterations to 0.05 percent of the pot | 940 | 1,020 |
| Memory of the stored values | 100 percent | 58 percent |
| Time per iteration | 1 | about 1.8 |

Compact storage trades time for memory. It is meant for subgames that do
not fit into memory otherwise. On the turn of the reference game one
iteration takes 0.278 s with compact storage instead of 0.120 s, a factor of
2.3, and the stored values need 24.8 MB instead of 41.8 MB. This is from
criterion on 2026-12-24 at a load average of 10 to 15. After the iterations
were made cheaper, one iteration takes 0.185 s with compact storage instead
of 0.074 s, a factor of 2.5, at a load average of 5 to 7.

## Lookups in a pack

`reisko bench --case lookup` writes a pack with made-up numbers for 60 flops
and looks up one hand at one decision 20,000 times. Three runs on 2026-12-24
at a load average of 10:

| Target of the PRD | Measured | Result |
|---|---|---|
| Library lookup of one decision point: under 1 ms | 23 to 33 microseconds for the frequencies, 23 to 30 microseconds for the values | Met |

Opening the pack took 0.14 ms, and 6.2 ms in the first run.

## A job on all flops

The library tool was run end to end on a job with all 1,755 flops. The job
is the file `crates/reisko-cli/tests/data/jobs/all-flops.json`. It is far
smaller than a job for study: each player has 22 hands, the flop has one
bet size and the all-in, and the turn and the river have no bets. The run
shows that the tool works at the full number of flops. It does not show
that a library with full ranges and a full tree can be built on this
machine. See [what the gaps mean](#what-the-gaps-mean).

```sh
cargo build --release -p reisko-cli
target/release/reisko generate crates/reisko-cli/tests/data/jobs/all-flops.json --out all.pack
target/release/reisko verify all.pack --sample 25
```

Measured on 2026-12-24 on the machine above with 4 threads, while it ran
other work with a load average of about 10:

| | Result |
|---|---|
| Flops solved | 1,755 of 1,755, all to the target of 0.3 percent of the pot |
| Exploitability | worst flop 0.300 percent of the pot, mean 0.241 percent |
| Iterations per flop | 20 to 200, median 70, mean 66 |
| Time of `generate` | 76 minutes |
| Pack | 87,780,947 bytes with 21,060 blocks |
| Pack size that `estimate` stated before the run | 87,776,417 bytes |
| `verify` with 25 flops solved again | valid, every flop as stored |

The time is an upper bound for this machine, because of the other work.
`estimate` stated about 5 to 10 hours for the job. It assumes 190 to 370
iterations per flop by default, which fits the wide ranges of the subgames
with the default tree. This job needed 66 on average. The time per
iteration that `estimate` measured fits the run: with 66 iterations it gives
about 80 minutes. Give `--iterations` to `estimate` when the iterations of a
job are known from a few of its flops.

## Preflop solver

The PRD sets no targets for the preflop solver. The numbers are from the
benchmarks `heads_up` and `multiway` of `reisko-preflop` in quick mode, at
100 big blinds with the default raise sizes, with showdown equity as the
value of a flop. The machine was under a load average of 4 to 6.

| Solve | Measured |
|---|---|
| Two players, 23 nodes, to 0.001 big blinds on the exact table of hand classes | 0.23 s for 110 iterations |
| Three players, 153 nodes, 2,000 sampled deals, 10 iterations and one evaluation | 37 ms |
| Six players, 71,985 nodes, 500 sampled deals, 5 iterations and one evaluation | 5.1 s on one thread, 2.6 s on four threads |

For three or more players the time grows with the number of nodes times the
number of deals, because in the first iterations most deals reach most
nodes. A probe outside the benchmarks, six players with 2,000 deals, took
10.4 s for 10 iterations on one thread and 5.0 s on four. A solve of six
players with a sample large enough for stable strategies, tens of thousands
of deals and a few hundred iterations, therefore takes on the order of an
hour on this machine. This has not been run to the end.

The multiway trees above leave out the all-in as an option at every
decision. With it the six-player tree has 82,247 nodes.

Two runs of the command with six players, with the all-in, 50,000 sampled
deals and four threads, on 2026-12-24 under a load average of about 10:

```sh
target/release/reisko solve preflop --players 6 --stack 2000
target/release/reisko solve preflop --players 6 --stack 10000 --max-iterations 100
```

| Stacks | Nodes | Iterations | Time | Largest gain of a seat from deviating |
|---|---|---|---|---|
| 20 big blinds | 14,135 | 300, the default limit | 6.4 minutes | 0.028 big blinds |
| 100 big blinds | 82,247 | 100 | 22.5 minutes | 0.127 big blinds |

Neither run reached the default target of 0.01 big blinds. The times are
upper bounds for this machine, because of the other work. A solve at 100
big blinds to the target has still not been run.

## Push/fold solver

Measured by the pull requests that added the solvers, on the same machine
under a higher load than that of 2026-12-23.

| Solver | Target of the PRD | Measured |
|---|---|---|
| Heads-up, 2 to 25 big blinds, chips or ICM, to a millionth of the blinds | Under 1 s | 5 to 11 ms |
| Three players, 5 to 20 big blinds, 50,000 sampled deals | Under 1 s | 0.15 to 0.4 s in chips, 0.4 to 0.8 s with ICM |

### The sample of deals by the number of seats

A game of three or more players is solved on a sample of deals. The default
sample grows with the seats: 50,000 deals for three players, 100,000 for
four, 200,000 for five and 400,000 for six to nine. Measured on 2026-12-24
with a release build on one thread, with equal stacks of 10 big blinds, no
ante and chips as the value, under a load average of 8 to 12:

| Seats | Deals | Iterations to the target | Time | Largest gain on 400,000 other deals |
|---|---|---|---|---|
| 3 | 50,000 | 20 | 0.2 s | 0.026 big blinds |
| 4 | 100,000 | 20 | 0.9 s | 0.051 |
| 5 | 200,000 | 20 | 3.6 s | 0.062 |
| 6 | 400,000 | 20 | 19 s | 0.083 |
| 7 | 400,000 | 30 | 57 s | 0.119 |
| 8 | 400,000 | 40 | 5.2 minutes | 0.153 |
| 9 | 400,000 | 50 | 16 minutes | 0.174 |

The target is the default: no seat gains more than one hundredth of the
blinds, 0.015 big blinds, on the deals of the solve. With the 50,000 deals
of three players, a solve of six or of nine seats did not reach it within
the default limit of 200 iterations, in 19 seconds and 10 minutes. The
larger sample needs fewer iterations, so it costs little time.

The last column shows the limit of a sample. A best response that is
computed on other deals finds a larger gain than the solve states, and the
gain grows with the seats, because each decision sees a smaller part of the
deals. It is an upper estimate: that best response is itself fitted to the
deals it is measured on. More deals reduce it slowly for many seats. With
six seats it was 0.109 big blinds for 50,000 deals and 0.083 for 400,000.
The numbers come from a program outside the repository that calls
`MultiwayGame::solve` and `MultiwayGame::evaluate` with a second seed. The
test `six_seats_need_the_larger_sample_to_reach_the_target` repeats the
comparison for six seats.
