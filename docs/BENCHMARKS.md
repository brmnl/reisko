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
cargo bench -p reisko-values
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
has the times of today on one thread, and
[a queue for the branches](#a-queue-for-the-branches) those on several
threads. With the solver of today the river needs 250 iterations to 0.3
percent, not 240.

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
these solves made 15 to 32, see
[checks of the exploitability](#checks-of-the-exploitability).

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

### Checks of the exploitability

A solve with the default options computes its exploitability at some of the
multiples of 10 iterations, not at all of them. After a check at iteration
`t`, counted from the start or from the last lock or unlock, the next check
is 10 iterations later if the exploitability is within two and a half times
the target. Else it is half the way to the iteration at which the target is
reached if the exploitability falls with the square of the iterations, and
at most `t` iterations later. The documentation of `SolveOptions` in
`reisko-postflop` has the rule and states how late a solve can end against a
check every 10 iterations:

- not at all, if the exploitability falls no faster than with the square of
  the iterations;
- less than twice as late, however fast it falls, if it stays at or below
  the target once it is there;
- without a bound, if the exploitability is at or below the target at one
  multiple of 10 iterations and above it again at the next.

A solve can ask for a check at every multiple of a number of iterations in
place of the predicted checks: with `--check-interval` of
`reisko solve postflop`, and with `solve.check_interval` of a job file. A
result and the manifest of a pack state the interval. See
[the command-line tool](CLI.md#the-schedule-of-the-checks).

Measured on 2026-12-25 with the solver of today, with 32-bit working values.
Every game was solved with a check every 10 iterations up to a limit, and
its exploitability at every multiple of 10 was recorded. The targets are 1,
0.5, 0.3, 0.2, 0.1, 0.05, 0.03, 0.02, 0.01, 0.005, 0.002, 0.001, 0.0005,
0.0002 and 0.0001 percent of the pot, as far as the game reaches them within
its limit.

| Game | Limit of iterations |
|---|---|
| The river of the reference game, with the reference tree and with the default tree | 3,000 and 3,500 |
| The turn of the reference game | 400 |
| A turn with the reference tree and about 100 hands a player with uneven weights | 3,000 |
| A river with 96 and 85 hands, with even and with uneven weights | 20,000 |
| A river with about 100 hands a player: plain, and with rake and compact storage | 1,500 and 3,000 |
| A river and a turn with about 200 hands a player and one bet | 600 and 1,500 |
| A river with about 20 hands a player | 2,000 |
| A turn on four spades with 14 and 10 hands and a raise, without isomorphism | 20,000 |
| A turn and two flops with 10 to 14 hands a player and one bet | 5,000 and 3,000 |
| The four flops of `docs/jobs/example.json` | 3,000 |
| Seven of these games again after a lock: solved to a target, then the decision after a check of the first player locked to a fixed strategy for all hands, then solved on | 1,500 to 8,000 after the lock |

The rule, applied to the recorded exploitability of these 311 solves: every
one ends at the iteration at which a check every 10 iterations ends it, and
none runs to its limit. The rule makes 8,495 checks where a check every 10
iterations makes 23,697.

Of these solves, 156 were also run in the solver with both schedules: six of
the games after a lock, the four flops of the job, the turn and the river
of the reference game and the river of about 20 hands. All end at the same
iteration.

With checks 10 iterations apart only within twice the target, one solve of
the solver before, with 64-bit working values, ended later: a river of about
20 hands to 0.001 percent, at 1,160 iterations for 1,060. Its exploitability
went up and down between one and two and a half times the target for
hundreds of iterations, and was at the target at one multiple of 10. That is
the third case above, and the reason for the two and a half.

The checks of solves of the reference game, as the iterations at which they
happen. The lists of the turn and of `river` are the rule applied to the
recorded exploitability, and the others are observed in the solver.

| Solve | A check every 10 iterations | Predicted checks |
|---|---|---|
| `reference-river` to 0.5 percent | 19, to 180 | 12: 0, 10, 20, 40, 80, 120, then every 10 to 180 |
| `reference-river` to 0.3 percent | 26, to 250 | 16: 0, 10, 20, 40, 80, 150, then every 10 to 250 |
| `reference-river` to 0.1 percent | 50, to 490 | 28: 0, 10, 20, 40, 80, 160, 280, then every 10 to 490 |
| `river` to 0.3 percent | 31, to 300 | 15: 0, 10, 20, 40, 80, 160, 220, then every 10 to 300 |
| `reference-turn` to 0.5 percent | 15, to 140 | 9: 0, 10, 20, 40, 80, 110, 120, 130, 140 |
| `reference-turn` to 0.3 percent | 20, to 190 | 12: 0, 10, 20, 40, 80, 130, then every 10 to 190 |
| `reference-river` to 0.3 percent, then a lock, to 0.3 percent again | 41, from 250 to 650 | 23: 250, 260, 270, 290, 330, 410, 490, then every 10 to 650 |

A check of the turn of the reference game takes 0.07 s, about as much as one
and a half iterations.
[32 bits, sums of folds and predicted checks](#32-bits-sums-of-folds-and-predicted-checks)
has the times.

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
thread, threads were still started for the cards of every line that reaches
the first dealt card. That changed later, see
[a queue for the branches](#a-queue-for-the-branches).

### 32 bits, sums of folds and predicted checks

Three changes of 2026-12-25 make a solve faster
([issue 196](https://github.com/brmnl/reisko/issues/196),
[decision record 0023](decisions/0023-iterations-compute-with-32-bits.md)).
The first keeps every iteration as it was. The other two change the results
of a solve.

- **Predicted checks.** A solve checks its exploitability at some of the
  multiples of 10 iterations, not at all of them: far from the target the
  distance between two checks at most doubles, and within two and a half
  times the target the checks are 10 iterations apart.
  [Checks of the exploitability](#checks-of-the-exploitability) has the
  rule and what was measured. With it, the reach of a player is no longer
  scaled for a fold and a showdown, which never read it.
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
| `reference-river` to 0.5 percent | 19 checks, to 180 | 12: 0, 10, 20, 40, 80, 120, then every 10 to 180 |
| `reference-river` to 0.3 percent | 26 checks, to 250 | 16: 0, 10, 20, 40, 80, 150, then every 10 to 250 |
| `reference-turn` to 0.5 percent | 15 checks, to 140 | 9: 0, 10, 20, 40, 80, 110, 120, 130, 140 |
| `reference-turn` to 0.3 percent | 20 checks, to 190 | 12: 0, 10, 20, 40, 80, 130, then every 10 to 190 |

Measured on 2026-12-25 on the machine of this page, with `reisko bench`.
Four builds ran in turns: `main` before the changes, and the build after
each of them. A number is the best of five runs for the turn on one thread,
of seven for the rivers and of three for the rest. The processor time is the
user and system time that the shell reports for the whole `reisko bench`
process, with the setup of the subgame. The machine ran other work with a
load average of 8 to 14, so the processor time is the better number where
both are given.

| Case of `reisko bench` | Before | Predicted checks | And sums of folds | And 32 bits | Load average |
|---|---|---|---|---|---|
| `reference-river` to 0.3 percent, one thread | 0.095 s, 240 iterations | 0.090 s | 0.078 s | 0.053 s, 250 iterations | 10 |
| `reference-river` to 0.5 percent, one thread | 0.073 s, 180 iterations | | | 0.038 s, 180 iterations | 10 |
| `reference-turn` to 0.5 percent, one thread | 12.40 s, with 11.71 s of processor time | 11.74 s, with 11.13 s | 10.20 s, with 9.79 s | 7.36 s, with 6.83 s | 8 to 10 |
| `reference-turn` to 0.3 percent, one thread | 17.87 s, with 15.99 s | | | 10.09 s, with 9.20 s | 10 to 11 |
| `reference-turn` to 0.5 percent, four threads | 11.54 s, with 13.25 s | | | 7.56 s, with 7.93 s | 10 to 12 |
| `reference-turn` with `--quick`, one thread | 95.7 ms per iteration, 72.1 ms per check | 90.2 and 71.4 ms | 81.2 and 71.6 ms | 58.4 and 74.9 ms | 11 to 12 |
| `river` to 0.3 percent, one thread | 0.473 s, 310 iterations | | | 0.248 s, 300 iterations | 12 |
| `reference-flop-no-raises` to 0.3 percent, four threads, one run | 253 s, with 464 s | | | 158 s, with 276 s | 11 to 14 |

- The turn of the reference game takes 6.8 s of processor time instead of
  11.7 s, 42 percent less, and 7.4 s instead of 12.4 s by the clock of this
  busy machine. It runs the same 140 and 190 iterations.
- The single runs of the turn to 0.5 percent on one thread, in processor
  time: 11.71 to 11.91 s before, 11.13 to 11.36 s with predicted checks,
  9.79 to 9.94 s with the sums of folds, and 6.83 to 6.89 s with 32 bits.
- The predicted checks leave out 6 of the 15 checks of this solve, and a
  check takes 0.07 s. That is 0.4 s of the 0.6 s that the first step
  saves. The first build of the schedule left out 11 checks and did not
  bound how late a solve ends.
- The builds with the sums of folds and with 32 bits solve the turn with
  the ranges that were renewed for them, see
  [the reference game](#the-reference-game). On one and the same game, the
  turn with the ranges of `main`, a program outside the repository ran 30
  iterations with each build, smallest of five runs at a load average of 8
  to 10: 73.0 ms per iteration before, 72.2 ms with predicted checks, 64.3
  ms with the sums of folds and 44.1 ms with 32 bits. A check took 67 to 69
  ms with every build.
- So an iteration of the turn costs 40 percent less, and a check as much as
  before: about one and a half iterations now.
- Four threads gave no gain in these runs, at a load average of 10 to 12.
  On the same day at a load average of 5 to 7, with the first build of the
  schedule, the turn took 5.9 s on four threads and 7.1 s on one.
- A run with `--quick` times the first two iterations, in which every hand
  still plays every action.
- The flop without raises ran once with each of two builds, the new one
  first. Its 276 s of processor time are at best 69 s on four idle cores.
  Earlier on the same day, at a load average of 7 to 8 and with the first
  build of the schedule, it took 127 s with 282 s of processor time, and
  206 s with 479 s before the changes.
- The peak memory of the process did not change: 48.0 to 48.1 MiB for the
  turn on one thread before and 48.1 to 48.2 MiB after, 48.7 to 48.9 MiB on
  four threads with both, and 1.43 GiB for the flop both times.

How far the results of a solve move, on the same game with both solvers:
the turn of the reference game with the ranges of `main` after 140
iterations, and the river after 240. The weight of a frequency is the reach
of the hand times the share of the other player's range that arrives at the
node. As a scale, the first row of each game compares the solver before with
itself ten iterations later.

| | Exploitability | Iterations to 0.5, 0.3 and 0.1 percent | Largest change of a frequency with a weight of 0.01 or more | The same for any weight | Mean change of a frequency by weight | Largest change of the value of a hand in chips, by player |
|---|---|---|---|---|---|---|
| Turn, before, 150 against 140 iterations | 0.439 percent | | 0.32 | 0.66 | 0.006 | 1.95 and 9.89 |
| Turn, before | 0.494 percent | 140, 190, 380 | | | | |
| Turn, with the sums of folds | 0.494 percent | 140, 190, 380 | 0.57 | 0.995 | 0.005 | 0.85 and 2.47 |
| Turn, with 32 bits too | 0.480 percent | 140, 190, 380 | 0.77 | 0.995 | 0.012 | 2.16 and 5.05 |
| River, before, 250 against 240 iterations | 0.273 percent | | 0.05 | 0.12 | 0.003 | 3.38 and 1.84 |
| River, before | 0.293 percent | 180, 240, 490 | | | | |
| River, with the sums of folds | 0.293 percent | 180, 240, 490 | below 0.0001 | below 0.0001 | below 0.000001 | 0.0001 and 0.0001 |
| River, with 32 bits too | 0.300 percent | 180, 250, 490 | 0.19 | 0.51 | 0.004 | 4.45 and 3.70 |

- The largest change of a value is over all hands. Among the hands with a
  weight of 0.01 or more it is 0.85 and 2.00 chips with the sums of folds
  and 2.16 and 4.30 chips with 32 bits too.
- On average by weight, a frequency of the turn moves twice as far as ten
  more iterations move it. That is an average. **Single numbers move much
  further, most of all where little reach arrives.** A frequency of a hand
  at a decision that almost no reach arrives at moves by 0.995, which is
  from one action to another.
- Measured on stored data, the packs of `docs/jobs/example.json` from the
  solver before and from this one: of the two flops that took 90 iterations,
  one takes 90 and one 70 now. On the flop with 90 iterations in both
  packs, `Ah Jd 5c`, the largest change of a frequency is 0.207, and the
  largest change of the value of an action is 24.5 chips of a pot of 100.
  Both are at the decision after a check and an all-in. The player in
  position goes all-in there with a frequency of 0.0001 to 0.0011 for every
  hand, in both packs. At the other decisions of this flop a frequency
  moves by 0.030 at most and a value by 3.4 chips, which is the value of
  that all-in.
- On the turn itself no frequency with a weight of 0.01 or more moves by
  more than 0.06. After 1,000 iterations the river is at 0.034 percent of
  the pot with both solvers.

#### Where 32 bits stop

32 bits carry 7 digits, and the regret of an action is a difference of two
values that are sums over hundreds of hands. So the exploitability of a
solve with 32-bit working values has a floor. Measured on 2026-12-25 on the
19 games of [the checks](#checks-of-the-exploitability), without the locks,
with a check every 10 iterations, against the solver before these changes,
whose working values have 64 bits. The exploitability is in percent of the
pot.

| Game | Iterations | With 32 bits: lowest, and at the end | With 64 bits: lowest, and at the end |
|---|---|---|---|
| A turn on four spades with 14 and 10 hands | 20,000 | 0.000188 after 8,240 iterations, 0.000336 | 0.000040 after 19,250 iterations, 0.000055 |
| A river with 96 and 85 hands | 20,000 | 0.000038, 0.000042 | 0.000028, 0.000031 |
| The same with uneven weights | 20,000 | 0.000028 after 15,090 iterations, 0.000035 | 0.000016, 0.000017 |
| A turn with 14 and 10 hands and one bet | 5,000 | 0.000119, 0.000133 | 0.000118 at the end |
| A turn with about 100 hands a player and the reference tree | 3,000 | 0.002024 at the end | 0.001955 at the end |
| The river of the reference game | 3,000 | 0.005174 at the end | 0.005066 at the end |

- Of the 198 targets from 1 percent to 0.002 percent that 64 bits reach
  within the limits of these games, 32 bits reach 197. The one that is
  left is 0.002 percent on the turn with about 100 hands, which 64 bits
  reach after 2,980 of 3,000 iterations.
- Where both reach a target after 100 iterations or more, 32 bits need
  between 0.70 and 1.50 times the iterations of 64 bits, and as many in the
  median of 156 solves.
- Of the 29 targets from 0.001 percent to 0.0001 percent that 64 bits
  reach, 32 bits reach 28. They never reach 0.0001 percent on the turn on
  four spades, where 64 bits take 9,680 iterations. They reach two targets
  of this size within the limit that 64 bits do not.
- So the floor was seen near 0.0002 percent of the pot on the smallest
  game, and it is below 0.00005 percent on the rivers that were run this
  long. Stored data has a target of 0.3 percent and a live solve one of 0.5.
- **A solve to a target below the floor of its game runs to its iteration
  limit and reports `converged: false`.** `reisko solve postflop` then also
  writes a line on standard error. The library tells the caller nothing
  else. The exploitability that it reports is exact, because the best
  response is computed with 64 bits.

Not measured: the time of a solve with compact storage, the criterion
benchmark `targets`, an idle machine and another processor.

### A queue for the branches

The threads of a solve take the branches below the first dealt card from a
shared queue, the largest branch first, and they are started once for all
lines of the starting street
([issue 55](https://github.com/brmnl/reisko/issues/55)). A solve gives the
same strategies, values, exploitability and number of iterations as before,
to the last bit. Every digest that the tests of `reisko-postflop` pin is as
it was, and the tests now compare it on 1, 2, 3, 4 and 8 threads.

Everything in this section was measured on 2026-12-25 on the machine of
this page, while it ran other work. Each paragraph states its load average.
The build before the change and the build after it ran in turns.

#### Where the time went

Before the change the first cards were split into one block of cards for
each thread, and the threads were started again at every line of the
starting street that reaches the first dealt card. Timers in a build outside
the repository measured one iteration of that solver, at a load average of 7
to 9. Each column is the iteration with the shortest time: of three runs of
40 iterations for the turn and of two runs of 6 for the flop on four
threads, and of one run of 40 and of 4 iterations on one thread. The times
of threads are by the clock, so a thread that waits for a core counts as at
work.

| One iteration before the change | `reference-turn` | `reference-flop-no-raises` |
|---|---|---|
| On one thread | 45.7 ms | 1,829 ms |
| Of it outside the branches, which runs on one thread | 1.6 to 1.8 ms | 20 ms |
| On four threads | 41.9 ms | 1,052 ms |
| Lines that reach the first dealt card, for both players together | 14 | 6 |
| Threads started | 56 | 24 |
| From the start of the threads of a line to their end, all lines together | 40.2 ms | 1,028 ms |
| Of it, the work of the thread of each line that worked longest | 12.9 ms | 1,019 ms |
| Work of each of the four threads | 10.7, 12.4, 11.2 and 11.2 ms | 958, 768, 958 and 646 ms |
| Cards of each thread | 12 each, of 48 river cards | 13, 13, 13 and 10, of 49 turn cards |

- **The turn lost its time on starting threads.** Its blocks were even, and
  the four threads worked about as long as each other: 45.5 ms together,
  for what one thread does in 44.0 ms. But of the 40 ms from the start of
  the threads to their end, the thread that worked longest worked 13 ms.
  The other 27 ms went into starting 56 threads in an iteration and waiting
  for them, on a machine where a new thread waits for a core. So four
  threads took 41.9 ms for 45.7 ms on one.
- **The flop waited for its longest block.** Starting threads costs it
  nothing: 24 starts in a second. The fourth block has 10 cards where the
  others have 13, and the thread that was done first worked 646 ms of
  1,019 ms. Together the four threads worked 3,330 ms on what one thread
  does in 1,809 ms. So the threads did not have a core each, and a thread
  that the system held back kept its whole block waiting.
- **The branches of the reference game are of one size.** No two suits are
  alike on `Ks 7d 4c`, so every turn card has 48 river cards. Branches of
  different sizes, which suit isomorphism gives, are not what held the
  reference game back. The benchmark below has such a flop.
- **The part outside the branches is small.** It is the starting street
  itself: its strategies, its folds and the showdowns of its all-ins, which
  deal the cards that are left on one thread. It is 4 percent of the turn
  and 1 percent of the flop on one thread. So four threads on four idle
  cores cannot be more than 3.6 times as fast as one for the turn and 3.9
  times for the flop. This part was not changed.

#### What changed

- **One start of the threads for all lines.** A walk of the starting street
  first finds the lines that reach the first dealt card and the reach of
  both players at each. Then the threads compute the values below every
  first card for all these lines. Then the walk of the starting street adds
  them up. An iteration of the turn starts threads twice, once for each
  player, where it started them 14 times.
- **A queue.** A thread takes the next card from a queue that all threads
  share, the card with the most boards below it first, until the queue is
  empty. No thread is done while cards wait.
- **The calling thread works too.** With four threads, three are started.
- **The same additions in the same order.** The values below the cards are
  added up in the order of the cards, whichever thread computed them, and a
  branch reads and writes only its own stored values.

The same timers after the change, in the runs next to those above:

| One iteration after the change | `reference-turn` | `reference-flop-no-raises` |
|---|---|---|
| On one thread | 44.5 ms | 1,664 ms |
| Of it outside the branches | 1.5 to 1.6 ms | 19 ms |
| Of it finding the lines and their reach | 0.03 ms | 0.02 ms |
| On four threads | 22.8 ms | 801 ms |
| Threads started | 6 | 6 |
| Work of each of the four threads | 18.9, 18.3, 16.3 and 17.5 ms | 780, 770, 774 and 754 ms |
| Cards that each thread took, of both players | 37, 17, 24 and 18 of 96 | 27, 19, 27 and 25 of 98 |

The best iteration of each of the three runs of the turn on four threads
took 41.9, 44.6 and 48.9 ms before and 22.8, 23.1 and 23.8 ms after. That of
each of the two runs of the flop took 1,052 and 1,068 ms before and 801 and
931 ms after. The threads now work until the last card is taken. Their
times add up to more than the time on one thread, 71 ms for 44.5 ms on the
turn: at this load a thread often waits for a core. In these iterations of
the turn a thread that was started took its first card 0.4 to 3 ms after
the start.

#### Solves

`reisko bench`, with both builds in turns. A time is that of the solve by
the clock. The processor time is the user and system time that the shell
reports for the whole process, with the setup of the subgame.

`reference-turn` to 0.5 percent of the pot, 140 iterations, nine runs for
each number of threads and build, at a load average of 5 to 10:

| Threads | Before: best, median | Before: processor time, median | After: best, median | After: processor time, median |
|---|---|---|---|---|
| 1 | 5.97 s, 7.57 s | 6.77 s | 6.86 s, 7.54 s | 6.68 s |
| 2 | 4.62 s, 6.22 s | 7.51 s | 4.22 s, 4.84 s | 7.36 s |
| 4 | 5.63 s, 6.76 s | 7.87 s | 3.69 s, 4.44 s | 7.58 s |

- **One thread is as fast as before.** The new build took less processor
  time in 7 of the 9 pairs of runs next to each other, and 0.12 s less in
  the median of the pairs. The single runs took 5.98 to 7.67 s of processor
  time before and 6.59 to 7.43 s after. The run of 5.98 s is also the best
  time by the clock, 5.97 s. The next best runs before took 6.66 s of
  processor time, and 6.83 s by the clock. So that run came at a moment with
  less other work, and no run of the new build did.
- **Four threads take a third less time than before on this busy
  machine:** 3.69 s for 5.63 s in the best run and 4.44 s for 6.76 s in the
  median. Before the change two threads were faster than four.
- The system time of a solve on four threads fell from 0.50 to 0.67 s to
  0.12 to 0.16 s. That is the starting of threads.
- The peak memory of the process grew by 4 to 6 MiB: 50.7 to 51.0 MiB on
  one thread for 46.8 to 46.9 MiB, and 53.1 to 53.3 MiB on four threads for
  47.5 to 47.7 MiB. The values below all first cards are now kept for all
  lines at once.
- Later that day the load average fell to 3 to 4. Four runs for each
  number of threads with the build after the change then took 6.96 to
  7.11 s on one thread, 4.17 to 4.31 s on two and 3.59 to 3.79 s on four,
  by the clock for the whole process. Four threads were 1.9 times as fast
  as one at that load. The build before the change was not run then.

`reference-flop-no-raises`:

| Run | Before | After | Load average |
|---|---|---|---|
| To 0.3 percent of the pot on four threads, one run | 112 s, with 277 s of processor time | 97.7 s, with 289 s | 4 to 5 |
| To 0.3 percent of the pot on one thread, one run | Not run | 280 s, with 253 s | 5 to 7 |
| `--quick` on one thread, best of three | 1.92 s per iteration | 1.89 s | 4 to 5 |
| `--quick` on two threads, best of three | 1.36 s | 1.33 s | 4 to 5 |
| `--quick` on four threads, best of three | 1.11 s | 1.02 s | 4 to 5 |

- The solve took 130 iterations with every build and every number of
  threads.
- On four threads the flop took 13 percent less time in this pair of runs.
  The three runs with `--quick` took 1.11, 1.27 and 1.73 s per iteration
  before and 1.02, 1.09 and 1.13 s after.
- Four threads solved the flop 2.9 times as fast as one thread, by the
  clock of the busy machine. Their processor time is 14 percent above that
  of one thread.
- A run with `--quick` on one thread took 6.6, 6.8 and 8.0 s of processor
  time before and 6.3, 6.5 and 7.3 s after, the new build less in each pair
  of runs.
- A run with `--quick` times the first two iterations, in which the system
  hands out the 1.5 GB of the stored values.

#### The speedup from one thread to four on a flop

The criterion benchmark `subgames` has a flop with branches of different
sizes. Run it with:

```sh
cargo bench -p reisko-postflop --bench subgames -- flop/monotone_wide_ranges
```

The flop is `Ks 7s 4s` with ranges of 241 and 299 hands that treat all
suits alike, one bet size and no raises: 96 nodes. With suit isomorphism
its 49 turn cards are solved as 23 branches: 10 spades with 22 river cards
each and 13 cards of another suit with 35 each. Its stored values need 81
MB. Without isomorphism there are 49 branches with 48 river cards each, and
the stored values need 280 MB. The time is that of one iteration, as
criterion estimates it from 10 samples. The build after the change ran
twice, before and after the build before the change, at a load average of 7
to 10.

| One iteration | Before | After, first run | After, second run |
|---|---|---|---|
| With isomorphism, 1 thread | 142 ms | 112 ms | 142 ms |
| With isomorphism, 2 threads | 140 ms | 69 ms | 91 ms |
| With isomorphism, 4 threads | 115 ms | 63 ms | 72 ms |
| Speedup from 1 thread to 4 | 1.2 | 1.8 | 2.0 |
| Without isomorphism, 1 thread | 435 ms | 384 ms | 427 ms |
| Without isomorphism, 2 threads | 393 ms | 198 ms | 278 ms |
| Without isomorphism, 4 threads | 304 ms | 164 ms | 185 ms |
| Speedup from 1 thread to 4 | 1.4 | 2.3 | 2.3 |

A second run of the two rows on one thread with the build before the change
gave 154 ms and 377 ms. So the times on one thread differ as much between
two runs of one build as between the two builds. A third run of the build
after the change, at a load average of 4 to 6, gave 121, 69 and 58 ms with
isomorphism and 352, 193 and 165 ms without it: a speedup of 2.1 from one
thread to four in both.

The criterion benchmark `targets` for the turn of the reference game, at a
load average of 8 to 10, first with the build before the change:

| Benchmark | Before | After |
|---|---|---|
| `reference_turn/1_iteration/1_thread` | 50.0 ms | 48.7 ms |
| `reference_turn/1_iteration/4_threads` | 49.2 ms | 32.8 ms |

#### What the numbers show and what they do not

- **They show a busy machine.** The load average was 3 to 10 on 4 cores, so
  four threads never had four cores. The speedups of this section are those
  of this machine at these moments.
- **They do not show four idle cores.** An idle machine was not measured.
  One and the same solve of the turn on one thread took between 6.0 and
  10.8 s by the clock in these runs, with 6.0 to 7.7 s of processor time.
- **Four threads take more processor time than one.** For the turn they
  take 7.6 s where one thread takes 6.7 s, and they took 7.9 s before the
  change. For the flop they took 289 s where one thread took 253 s, and
  277 s in the run before the change, one run each. Why the flop took more
  processor time after the change than before it was not looked into. The
  threads now work at the same time more often, and work that shares the
  memory of the machine may take more processor time then.
- **The parts of the change were not measured one by one:** the single
  start of the threads, the queue, and the calling thread that takes cards
  too.
- Other processors were not measured.

### Memory on top of the stored values

The memory limit of a solve counts its stored values: a regret and a part
of the average strategy for every action, hand and board of every decision.
`Subgame::memory_bytes` computes them before a solve allocates, and every
command states them. A process that solves holds more:

- **The process itself**, with the tool and its libraries.
- **The subgame.** It prepares the showdowns of both players for every set
  of five board cards, with an entry for every hand: one set for a river,
  48 for the turn of the reference game and 1,176 for its flop. They are
  prepared when the subgame is set up, before a number of threads is known.
- **The working memory of the iterations.** Every thread has a stack of
  32-bit numbers for the visits of the nodes. The values below every first
  dealt card are kept for all lines of the starting street at once, since
  the threads take the cards from [a queue](#a-queue-for-the-branches).
- **The working memory of a check of the exploitability.** A check
  allocates its own lists and frees them: the same as an iteration, with
  64-bit numbers and two values for every hand.

None of this is counted by the limit. The working memory depends on the
number of threads, and a job has none: its limit is checked when the job is
read, on any machine.

Measured on 2026-12-26 at a load average of 9 to 20, in three batches of
runs within two hours. `reisko bench` reports the largest resident memory of
the process after a case, as `/proc/self/status` gives it. Every run had one
case, so the number is that of the case. A run with `--quick` times two
iterations and one check of a turn or a flop, and a run without it solves
to the target. A river is always solved:

```sh
target/release/reisko bench --quick --case reference-river --threads 1
target/release/reisko bench --quick --case reference-turn --threads 1
target/release/reisko bench --case reference-turn --threads 4 --target 0.005
target/release/reisko bench --quick --case reference-flop-no-raises --threads 4 --memory-limit 2GiB
target/release/reisko bench --case reference-flop-no-raises --threads 1 --memory-limit 2GiB
```

| Subgame | Stored values | Threads | Peak with `--quick` | Peak of a solve | On top of the stored values |
|---|---|---|---|---|---|
| `reference-river` | 0.2 MiB | 1 | 5.9 to 6.3 MiB, 5 runs | The same runs | 5.7 to 6.1 MiB |
| `reference-river` | 0.2 MiB | 4 | 6.4 to 6.8 MiB, 3 runs | The same runs | 6.2 to 6.6 MiB |
| `reference-turn` | 39.9 MiB | 1 | 50.4 to 51.0 MiB, 8 runs | 50.7 to 51.2 MiB, 8 runs to 0.5 percent | 10.5 to 11.4 MiB, 26 to 28 percent |
| `reference-turn` | 39.9 MiB | 4 | 51.1 to 51.6 MiB, 8 runs | 53.2 to 53.7 MiB, 8 runs to 0.5 percent | 11.2 to 13.8 MiB, 28 to 35 percent |
| `reference-flop-no-raises` | 1,428.7 MiB | 1 | 1,466.7 to 1,467.4 MiB, 4 runs | 1,467.5 to 1,467.8 MiB, 2 runs to 0.3 percent | 38.0 to 39.0 MiB, 2.7 percent |
| `reference-flop-no-raises` | 1,428.7 MiB | 4 | 1,468.1 to 1,468.7 MiB, 4 runs | 1,468.9 to 1,469.5 MiB, 2 runs to 0.3 percent | 39.4 to 40.8 MiB, 2.8 to 2.9 percent |

A subgame that is above the limit of a run is set up and not solved, and
the peak of the next case shows what it held. Three runs with
`--quick --threads 1 --memory-limit 1MB`, in which the river with the
default tree is the only case that is solved:

| Cases | Peak after `river` |
|---|---|
| `river` alone | 6.6 MiB |
| `reference-turn`, set up and not solved, then `river` | 6.9 MiB |
| `reference-flop-no-raises`, set up and not solved, then `river` | 36.1 MiB |

- **The memory on top is small against a flop and not against a turn.** It
  is under 3 percent of the stored values of the flop, and 26 to 35 percent
  of those of the turn. For the river it is about 30 times the stored
  values.
- **Most of it is there before a solve for the flop, and not for the
  turn.** The process with the flop set up holds 36.1 MiB before a solver
  exists, of the 38.0 to 40.8 MiB that it holds on top of the stored values
  at its peak. The process with the turn set up holds at most 6.9 MiB, of
  10.5 to 13.8 MiB.
- **Four threads hold more than one:** 2 to 3 MiB more in a solve of the
  turn and 1 to 2 MiB more in a solve of the flop. More than four threads
  were not measured.
- **The parts of a solve were not measured one by one.** The numbers are
  the peak of the whole process. How much of what a solve adds is the
  working memory of the iterations and how much that of a check was not
  measured.
- The peaks of the second batch are about 0.5 MiB below those of the first
  and of the third for the turn. The ranges hold all three.
- **A tree with more lines holds more.** `turn`, the turn with the default
  tree, has 39 lines that reach the river where `reference-turn` has 7. In
  two runs of all cases with `--quick` on two threads the process peaked at
  306.3 and 307.4 MiB after it, with 255.4 MiB of stored values: 50.9 to
  52.0 MiB on top, 20 percent.
- The solves took 140 iterations for the turn and 130 for the flop, as in
  every other section. The times of these runs are not listed: the machine
  was busier than for the sections above.

### Against the targets

The targets are those of
[section 15 of the PRD](PRD.md#15-non-functional-requirements). They refer
to the reference game and to the hardware of this page. A target that is
not met is a goal. The measured numbers are those of 2026-12-25, after the
iterations got 32 bits, the folds their sums from the tree and the solves
predicted checks. The numbers of the same runs before these changes are
beside them as "before", and those before the iterations were made cheaper
as "at first". The flop was measured once more on that day, after the
threads got [a queue for the branches](#a-queue-for-the-branches).

| Target of the PRD | Measured | Result |
|---|---|---|
| River subgame of the reference game, to 0.3 percent of the pot: under 1 s on one core | 0.05 s. Before: 0.10 s. At first: 0.14 s | Met |
| Turn-and-river subgame of the reference game, to 0.5 percent of the pot: under 5 s on one core | 7.4 s on the busy machine, with 6.8 s of CPU time. Before: 12.4 s, with 11.7 s of CPU time. At first: 17.5 s, with 16.8 s of CPU time | Missed by a factor of 1.4 to 1.5. Before: 2.3 to 2.5. At first: 3.5 |
| The same subgame: under 512 MB | 53.2 to 53.7 MB on one thread and 55.8 to 56.3 MB on four, as the peak of the process on 2026-12-26: see [memory on top of the stored values](#memory-on-top-of-the-stored-values). Before the threads took the branches from a queue: 50 MB | Met |
| Flop subgame of the reference game without raises, to 0.3 percent of the pot: about a minute on 4 cores | 1.6 minutes on four busy cores, at a load average of 4 to 5. 4.8 minutes of CPU time, so at best 1.2 minutes on four idle cores. Without the queue for the branches: 1.9 minutes in a run next to that one, and 2.6 minutes at a load average of 11 to 14, with 4.6 minutes of CPU time. Before: 4.2 minutes in a run next to that one, with 7.7 minutes of CPU time. At first: 7.9 minutes, with 11.5 minutes of CPU time | Missed by a factor of 1.2 to 1.6. Without the queue: 1.2 to 2.6. Before: 1.9 to 4.2. At first: 3 to 8 |
| The same subgame: under 2 GB | 1.54 GB | Met |
| Flop subgame of the reference game with its raise: no target on this hardware | Needs 15.4 GB of stored values. Not run | Does not fit |

To 0.3 percent of the pot, the accuracy of stored data, the turn subgame
takes 10.1 s on one thread, with 9.2 s of CPU time. Before the changes of
2026-12-25 it took 17.9 s, with 16.0 s of CPU time, and before the
iterations were made cheaper 26.8 s.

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
  140 iterations of 0.044 s and 9 checks of the exploitability of 0.07 s. On
  2026-12-24, after the iterations were made cheaper, it took about 11
  seconds, with iterations of 0.07 s and 15 checks
  ([issue 52](https://github.com/brmnl/reisko/issues/52)), and before that
  about 17 seconds. The reference game closed most of the gap, the cheaper
  iterations a part of the rest, and the 32 bits, the sums of the folds and
  the predicted checks another part
  ([issue 196](https://github.com/brmnl/reisko/issues/196)). What is left, a
  factor of 1.4 to 1.5, is the goal for further tuning. Two changes that were
  measured for issue 196 were not taken, because they change what a solve
  means: without the hands of a weight below 0.01 a solve took 10 percent
  less, and with a stronger discount of the early iterations it needed 130
  iterations instead of 140.
- **Four threads speed up a turn solve by less than a factor of two on
  this busy machine.** Since the threads take the river cards from a queue
  and are started once for all lines of the turn, a solve to 0.5 percent
  took 3.7 s on four threads and 6.9 s on one, the best of nine runs each
  at a load average of 5 to 10, with 7.6 s of CPU time instead of 6.7 s.
  See [a queue for the branches](#a-queue-for-the-branches). The part of an
  iteration that the threads do not share bounds the gain on four idle
  cores at a factor of 3.6. The rest of this point is from before the
  queue. On
  2026-12-25, at a load average of 5 to 7, a solve to 0.5 percent took 5.9 s
  on four threads and 7.1 s on one, and used 8.1 s of CPU time instead of
  7.1 s. Later that day, at a load average of 10 to 12, it took 7.6 s on
  four threads and 7.4 s on one, with 7.9 s of CPU time instead of 6.8 s.
  After the iterations were made cheaper, on 2026-12-24, it took 6.8 s
  on four threads and 10.8 s on one, and used 12.7 s of CPU time instead of
  10.7 s. The first measurement, before that change and at a load average
  of 5 to 8, had found no gain: 15.4 s instead of 17.5 s to 0.5 percent, and
  28.0 s instead of 26.8 s to 0.3 percent. The build before the change was
  measured again at a load average of 7 and took 9.9 s on four threads. So
  the gain depends on what else the machine runs. An idle machine was not
  measured. The threads share the work below the first dealt card. In a
  turn subgame that is the river card: every line of the turn that reaches
  the river started threads for the river cards, and the work below one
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
  solver reports the memory of its stored values before it allocates them
  and refuses to start above a limit.
- **The flop without raises meets its memory target and misses its time
  target.** It needs 1.50 GB, or 0.90 GB with compact storage. To 0.3
  percent of the pot it took 1.6 minutes on four busy cores on 2026-12-25,
  at a load average of 4 to 5, since the threads take the turn cards from
  [a queue](#a-queue-for-the-branches). Its 4.8 minutes of CPU time allow
  1.2 minutes on four idle cores at best, which is still above the target.
  Without the queue it took 1.9 minutes in a run next to that one, 2.6
  minutes at a load average of 11 to 14 and 2.1 minutes at a load average
  of 7, with 4.6 to 4.7 minutes of CPU time. On 2026-12-24,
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
value of a flop. The row of two players was measured under a load average
of 4 to 6. The rows of three and of six players were measured again on
2026-12-26 under a load average of 10 to 11, after the model began to
sample the flops of three or more players
([the equity model](#the-equity-model-for-three-or-more-players)). With the
product model before, they took 37 ms, and 5.1 s on one thread and 2.6 s on
four, under a load average of 4 to 6.

| Solve | Measured |
|---|---|
| Two players, 23 nodes, to 0.001 big blinds on the exact table of hand classes | 0.23 s for 110 iterations |
| Three players, 153 nodes, 2,000 sampled deals, 10 iterations and one evaluation | 0.15 s |
| Six players, 71,985 nodes, 500 sampled deals, 5 iterations and one evaluation | 20.2 s on one thread, 10.7 s on four threads |

For three or more players the time of the solver grows with the number of
nodes times the number of deals, because in the first iterations most deals
reach most nodes. The time of the model does not depend on the deals of the
solver: every flop of three or more players that a deal reaches costs the
same in every iteration. With few deals, as in these benchmarks, the model
takes most of the time. With the product model, a probe outside the
benchmarks, six players with 2,000 deals, took 10.4 s for 10 iterations on
one thread and 5.0 s on four. A solve of six players with a sample large
enough for stable strategies, tens of thousands of deals and a few hundred
iterations, takes on the order of an hour on this machine. The runs below
stop earlier.

The multiway trees above leave out the all-in as an option at every
decision. With it the six-player tree has 82,247 nodes.

Two runs of the command with six players, with the all-in, 50,000 sampled
deals and four threads, on 2026-12-24 under a load average of about 10, with
the product model:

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
big blinds to the target has still not been run. The next section has runs
with the sampled model.

### The equity model for three or more players

A flop of three or more players is valued by sampled showdown equities:
1,000 deals for each player of the flop
([decision record 0027](decisions/0027-sampled-showdown-equities-for-three-or-more-players.md)).
Before, the model multiplied the equities of a hand against each range.
The sample is closer to the equity and costs more time for an edge.

#### One edge

The time for the values of one edge, with the same range for every player:
all hands, or about a fifth of the hands. The columns "before" and "after"
were measured once, on 2026-12-26 on the Intel N95, by a program that is
not in the repository. It holds the product model of the commit before
next to the new model and calls them in turn, 30 times each, so that both
saw the same load. The product model is not in the tree any more, so the
tree cannot repeat these two columns. The load average was 14 to 15, so
the least of the 30 times is stated next to the median. The last column
can be repeated: it is the mean of the benchmark `model` of
`reisko-values`, run with `cargo bench -p reisko-values` under a load
average of 11 to 14.

| Players | Ranges | Product, before: median and least | Sample of 1,000 deals, after: median and least | Benchmark `model` |
|---|---|---|---|---|
| 3 | all hands | 0.69 and 0.67 ms | 0.83 and 0.74 ms | 2.0 ms |
| 4 | all hands | 2.01 and 0.90 ms | 1.40 and 1.14 ms | 1.9 ms |
| 5 | all hands | 1.12 and 1.06 ms | 1.93 and 1.61 ms | not in the benchmark |
| 6 | all hands | 1.32 and 1.28 ms | 2.65 and 2.46 ms | 3.5 ms |
| 9 | all hands | 4.22 and 2.14 ms | 28.0 and 12.5 ms | 18.1 ms |
| 3 | a fifth of the hands | 0.28 and 0.26 ms | 0.77 and 0.67 ms | 0.92 ms |
| 4 | a fifth of the hands | 0.36 and 0.35 ms | 1.19 and 1.07 ms | 1.7 ms |
| 5 | a fifth of the hands | 0.44 and 0.42 ms | 1.69 and 1.54 ms | not in the benchmark |
| 6 | a fifth of the hands | 0.53 and 0.50 ms | 2.65 and 2.45 ms | 3.2 ms |
| 9 | a fifth of the hands | 0.86 and 0.82 ms | 33.0 and 22.8 ms | 28.0 ms |

By the least times, an edge of three to six players takes 1.1 to 1.9 times
as long as before with all hands and 2.6 to 4.9 times as long with a fifth
of the hands. An edge of nine players takes 6 to 28 times as long.

The product took longer for wide ranges, because it summed over the
classes of every range. The sample takes longer for many players, because
a deal of the others is drawn again when two hands share a card. With
eight others and all hands, each next hand must avoid the cards before it:
the chance is 1,225 of 1,326 for the second hand, then 1,128, 1,035, 946,
861, 780 and 703 of 1,326. The product is 0.0886, so one draw in 11.3 is
kept and 10.3 of 11.3 draws are dealt again. The test
`a_draw_of_eight_hands_is_dealt_again_as_often_as_the_cards_say` of
`reisko-values` computes the product and counts the draws. With narrow
ranges that share many hands a deal is dealt again more often still, and
after 128 draws it is left out:
[decision record 0027](decisions/0027-sampled-showdown-equities-for-three-or-more-players.md)
has the numbers.

The first edge of three or more players in a process builds the table of
the boards: 4,096 boards with the strength of every hand, 17 MB. It took
0.4 s in the program and 0.6 s in the benchmark, under these loads.

#### A whole solve

Solves with `reisko solve preflop` before and after, in turn, on 2026-12-26.
"Before" is the command built from the commit before the sampled model.
The CPU time is the user time of the command. The machine ran other work
the whole time, and the tests of this change ran next to some of the
solves, so the times are upper bounds and not clean measurements. The
solves of three and of six players also wrote their result with `--json`,
which is 1 MB to 430 MB of text and part of the time.

```sh
reisko solve preflop --players 3 --stack 10000
reisko solve preflop --players 3 --stack 10000 --max-iterations 1000
reisko solve preflop --players 6 --stack 2000 --threads 4
reisko solve preflop --players 9 --stack 1500 --deals 10000 --max-iterations 30 --threads 4
reisko solve preflop --players 6 --stack 10000 --max-iterations 100 --threads 4
```

| Solve | Nodes and flops | Before | After | Load average |
|---|---|---|---|---|
| Three players, 100 big blinds, one thread | 223 and 28 | 270 iterations to the target: 7.2 s of CPU, 8.3 s by the clock | 300 iterations, the limit: 9.9 s of CPU, 12.2 s by the clock | 11 to 12 |
| The same with a limit of 1,000 iterations | | | 570 iterations to the target: 16.8 s of CPU, 18.9 s by the clock | 10 |
| Six players, 20 big blinds, four threads | 14,135 and 765 | 300 iterations, the limit: 314 s of CPU, 5.8 minutes by the clock | 300 iterations, the limit: 490 s of CPU, 10.0 minutes by the clock | 12 to 17 |
| Nine players, 15 big blinds, 10,000 deals, four threads | 295,135 and 6,180 | 30 iterations: 356 s of CPU, 3.1 minutes by the clock | 30 iterations: 510 s of CPU, 4.4 minutes by the clock | 9 to 12 |
| Six players, 100 big blinds, four threads | 82,247 and 4,828 | 100 iterations: 896 s of CPU, 13.7 minutes by the clock | 100 iterations: 1,213 s of CPU, 14.8 minutes by the clock | 9 to 14 |

An iteration of three players took 27 ms of CPU before and takes 33 ms.
The solve of six players at 20 big blinds takes 1.56 times the CPU time.
The largest gain of a seat from deviating after the solve of three players
was 0.0098 big blinds before, with the target reached, and is 0.0124 at
the limit of 300 iterations and 0.0100 after 570. After the solve of six
players at 20 big blinds it was 0.0285 and is 0.0305.

The solve of nine players takes 1.43 times the CPU time, and the solve of
six players at 100 big blinds 1.35 times. With six players at 100 big
blinds the largest gain after 100 iterations was 0.127 big blinds with the
product and is 0.135 with the sample. Neither is near the target of 0.01,
and the change does not bring this solve closer to it. With nine players
the largest gain after 30 iterations was 0.891 big blinds and is 0.897.

The cost of the model does not fall with the deals of the solver. The
benchmark `multiway` of `reisko-preflop` has few deals, 2,000 for three
players and 500 for six, and takes four times as long as before: see
[the table above](#preflop-solver). A way to lower the cost that is not
taken here: the solver could tell the source how many of its deals reach
an edge, so that a flop that few deals reach is valued with fewer deals of
the model.

#### The line of a game of three or more players

Since 2026-12-27 the model moves the showdown shares of every flop of a
game of three or more players along a line
([decision record 0028](decisions/0028-a-line-through-the-equal-share-for-games-of-three-or-more-players.md)).
The line itself is a multiplication and a few additions for every hand
class. The numbers above were measured before it. Solves with
`reisko solve preflop` before and after, in turn, on 2026-12-26 and
2026-12-27, while the machine ran other work. The time is the user time of
the command, and the solves also wrote their result with `--json`.

```sh
reisko solve preflop --players 3 --stack 10000 --target 0.000001
reisko solve preflop --players 6 --stack 2000 --threads 2
```

| Solve | Before | On the line | Load average |
|---|---|---|---|
| Three players, 100 big blinds, 300 iterations, one thread, three runs each | 9.80, 9.89 and 9.84 s | 10.64, 10.60 and 10.84 s | 20 to 24 |
| Six players, 20 big blinds, 300 iterations, two threads, one run each | 505 s | 520 s | 3 to 6 |

The solutions differ, so the times compare two different solves and not
the cost of the line alone. On the line the button raises 45 percent of
its hands instead of 34 with three players. Fewer hands reach a flop, not
more: 44.1 percent instead of 72.4, measured once on 2026-12-28 with a
program that is not in the repository, on the 50,000 deals of the solve
with the seed 0. Where the extra time goes was not measured. The default
command of three players reaches its target of 0.01 big blinds
after 340 iterations, where it needed 570 before. It still ends at the
default limit of 300 iterations, with a largest gain of 0.0108 big blinds.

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
