# Benchmarks

This page states how the solvers perform against the targets of the
[product requirements document](PRD.md#15-non-functional-requirements), what
was measured, and where a target is missed.

The command `reisko bench` runs the same three postflop subgames and
lookups in a pack on any machine and states the machine. See
[the command-line tool](CLI.md#reisko-bench).

The numbers come from the criterion benchmarks in the repository. Run them
with:

```sh
cargo bench -p reisko-postflop --bench targets
cargo bench -p reisko-pushfold
cargo bench -p reisko-preflop
```

## Hardware and conditions

- Processor: Intel N95, 4 cores without hyper-threading. It is a low-power
  processor.
- Memory: 16 GB.
- Rust 1.100.1, release profile, default target features.
- Date: 2026-12-23, at the commit that adds this page.
- The machine ran other work during the measurements, with a load average of
  3 to 5 on its 4 cores. Times on one thread were checked against CPU time
  and agree within 20 percent. Times on four threads are too high, because
  the threads did not have four idle cores.

## Postflop solver

All three subgames are a single-raised pot between the button and the big
blind at 100 big blinds: a pot of 5.5 big blinds and 97.5 big blinds behind.
The ranges are in `crates/reisko-postflop/benches/targets.rs`: 422 to 437
hands for the big blind and 511 to 527 for the button, depending on the
board. The target of every solve is an exploitability of 0.3 percent of the
pot, checked every 10 iterations with an exact best response. The number of
iterations a solve needs does not depend on the machine.

| Subgame | Tree | Iterations | Time | Memory |
|---|---|---|---|---|
| River, `Ks 7d 4c 3h 2s` | Default: two bet sizes, two raise sizes, all-in, three raises | 300 | 0.64 s on one thread | 1 MB |
| Turn, `Ks 7d 4c 3h` | Default | 370 | 0.68 s per iteration and 0.67 s per check on one thread: about 4.6 minutes | 268 MB of stored values, 274 MB at the peak |
| Flop, `Ks 7d 4c` | Two bet sizes and all-in, no raises | 190 | 3.9 s per iteration on four threads: about 14 minutes. 7.5 s of CPU time per iteration: about 26 minutes of CPU time | 2.98 GB of stored values, 3.01 GB at the peak |

The river solve was timed as a whole. The turn and flop times are the time
of one iteration and one check from criterion, multiplied by the counts.

### Against the targets

| Target of the PRD | Measured | Result |
|---|---|---|
| River subgame: under 1 s on one core | 0.64 s | Met |
| Turn-and-river subgame: about 1 to 5 s on one core | About 4.6 minutes | Missed by a factor of about 55 |
| Turn-and-river subgame: under 512 MB | 274 MB | Met |
| Flop subgame, two sizes: about a minute on 4 to 8 cores | About 14 minutes on four busy cores. 26 minutes of CPU time, so at best about 7 minutes on four idle cores | Missed by a factor of 7 to 14 |
| Flop subgame, two sizes: under 2 GB | 3.0 GB without raises | Missed by a factor of 1.5 |

### What the gaps mean

- **The flop with raises does not fit.** With the default tree, the flop
  subgame of this page needs 52.9 GB for its stored values, and 26.2 GB with
  one raise per street. The solver reports this before it allocates and
  refuses to start above a limit. The flop row above uses a tree without
  raises for this reason.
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
- **The turn target assumes a smaller game than the one measured here.** The
  default tree of the turn subgame has 1,716 nodes, because stacks of 17
  times the pot allow three raises on both streets. With the measured 0.68 s
  per iteration, a solve in 5 s would have to stop after 7 iterations. Tuning
  can bring a small factor, not a factor of 55. Reaching the target needs a
  smaller tree, a looser accuracy or faster hardware. Which of them defines
  the target is an open decision
  ([issue 74](https://github.com/brmnl/reisko/issues/74)).

### Steps taken so far

| Change | Effect, CPU time on one thread |
|---|---|
| Value and best response in one walk | A check of the exploitability takes 1.2 s instead of 2.2 s on the turn subgame |
| Showdowns prepared per board, folds summed per card | 300 river iterations take 0.64 s instead of 1.16 s. Five turn iterations take 4.0 s instead of 6.8 s |
| Skipping lines without reach of the other player | No gain on this tree. Not merged |

### Compact storage

`Storage::Compact` keeps regrets as 16-bit floats and the average strategy
as 16-bit shares. Measured by the pull request that added it, on the river
subgame above with the default tree:

| | Full storage | Compact storage |
|---|---|---|
| Iterations to 0.3 percent of the pot | 310 | 320 |
| Iterations to 0.05 percent of the pot | 940 | 1,020 |
| Memory of the stored values | 100 percent | 58 percent |
| Time per iteration | 1 | about 1.8 |

Compact storage trades time for memory. It is meant for subgames that do
not fit into memory otherwise.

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
iterations per flop by default, which fits the wide ranges of the reference
subgames. This job needed 66 on average. The time per iteration that
`estimate` measured fits the run: with 66 iterations it gives about 80
minutes. Give `--iterations` to `estimate` when the iterations of a job are
known from a few of its flops.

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
under a higher load.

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
