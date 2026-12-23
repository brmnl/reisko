# Benchmarks

This page states how the solvers perform against the targets of the
[product requirements document](PRD.md#15-non-functional-requirements), what
was measured, and where a target is missed.

The numbers come from the criterion benchmarks in the repository. Run them
with:

```sh
cargo bench -p reisko-postflop --bench targets
cargo bench -p reisko-pushfold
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

## Push/fold solver

Measured by the pull requests that added the solvers, on the same machine
under a higher load.

| Solver | Target of the PRD | Measured |
|---|---|---|
| Heads-up, 2 to 25 big blinds, chips or ICM, to a millionth of the blinds | Under 1 s | 5 to 11 ms |
| Three players, 5 to 20 big blinds, 50,000 sampled deals | Under 1 s | 0.15 to 0.4 s in chips, 0.4 to 0.8 s with ICM |
