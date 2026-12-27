# Reisko GTO Solver

A No-Limit Hold'em poker solver library and command-line tool written in Rust.

Reisko GTO computes game theory optimal (GTO) strategies for study and training
applications. It solves exactly where the game allows it and reports how far
every other solution is from equilibrium.

## Status

Version 0.1.0 is the first release. It is a tag and a GitHub release of the
source. Nothing is published on crates.io and the API is unstable.

Crates so far:

- `reisko`: the umbrella crate. It re-exports the library crates below as
  modules and has the examples.
- `reisko-cards`: cards, decks, shuffles and suit isomorphism.
- `reisko-cfr`: counterfactual regret minimization and exact best response
  for two-player zero-sum games.
- `reisko-cli`: the command `reisko`, which solves a single push/fold,
  preflop or postflop spot, estimates the memory, the storage and the time
  of a library job, generates the pack of a job in one run or in parts,
  iterates preflop and the flops of its lines, checks, shows and compares
  packs, and evaluates decisions, shows ranges, reports across flops and
  samples spots from a pack, and the job files that describe such a job.
- `reisko-eval`: the hand evaluator for 5, 6 and 7 cards, and equity by exact
  enumeration or seeded Monte Carlo.
- `reisko-job`: the description of a library job: one situation with its
  ranges, pot, stack, rake and betting tree, and the flops it is solved on.
  The manifest of a pack holds its job. The crate also solves one flop of a
  job and returns the blocks of a pack for it.
- `reisko-player`: a player that chooses actions with the frequencies of a
  stored strategy, with a seed, a mapping of bet sizes outside the tree and
  style profiles. It plays the decisions before the flop from a solved
  preflop tree, the flop from a pack and the turn and the river from a live
  solve. In a pot with three or more players after the flop, where no
  solution exists, it follows a few documented rules.
- `reisko-postflop`: the heads-up postflop solver for flop, turn and river
  subgames with rake, with exact exploitability.
- `reisko-preflop`: the betting tree of the round before the flop for 2 to 9
  players, with blinds, antes, a straddle and raise sizes per seat, a
  solver for two players on the 169 hand classes that reports its
  exploitability, and a solver for up to nine players on a seeded sample of
  deals that reports what each seat could gain by deviating. Both value
  stacks as chips or as prize equity in a tournament.
- `reisko-pushfold`: push/fold solvers for heads-up and for 3 to 9 players
  with chip or ICM values, ICM prize equity (Malmuth-Harville) for 2 to 9
  players, and the exact preflop all-in equity between the 169 hand classes.
- `reisko-ranges`: range notation, weights, hand classes and card removal.
- `reisko-reader`: lookups in pack files for applications that do not need
  the solver, with few dependencies.
- `reisko-store`: the storage of strategy data: the pack format with its
  writer and parser, and the quantization of frequencies and values to 8 or
  16 bits with stated error bounds.
- `reisko-study`: study functions on packs. This version evaluates a
  decision: every action with its value and its frequency in the stored
  strategy, the best action and the loss of a selected action. It also
  shows the range at a decision by hand and by hand class, with the
  category of every hand on the flop and a summary per action. A report adds
  up a decision over all flops of a pack by flop type, and a seeded sampler
  selects spots for drills. Decisions of the turn and the river are evaluated
  against a live solve. It is a safe re-solve if the pack holds the values
  of the hands at the start of the turn, and a solve from the ranges of the
  stored strategy if not, and every result says which. In a solve from the
  ranges, decisions can be fixed to a declared strategy (node locking). The
  values of the hand classes at the start of the flop are a source of
  position values for the preflop solver.
- `reisko-tree`: the betting tree of a heads-up subgame, built from bet sizes,
  stacks and rake.
- `reisko-values`: the interface for the value of a position at the edge of
  a solve, and a simple model behind it: showdown equity with stated
  adjustments, exact for two players and sampled with a seed for three or
  more. In a game of three or more players a line through the equal share
  of the pot stands for the betting after the flop.

The scope, architecture and build order are described in the
[product requirements document](docs/PRD.md).

## Planned scope

- Cards core: cards, deck with seeded shuffles, hand evaluator, equity, ranges
  and suit isomorphism.
- Push/fold solver: all-in or fold equilibria for 2 to 9 players, with chip EV
  and ICM.
- Postflop solver: heads-up flop, turn and river subgames with configurable bet
  trees and rake.
- Preflop solver: 2, 6 and 9 players with configurable sizings.
- Library tool: batch generation of strategy libraries in a compact, indexed
  storage format.
- Live subgame solving: turn and river re-solves from stored flop solutions
  within time and memory budgets.
- Evaluation, study and training APIs: action values, frequencies and EV loss
  with accuracy metadata, spot sampling, range views and reports.

Every solution states its exploitability, computed by an exact best response.

## Out of scope

- A graphical study application. The project ships a library and command-line
  tools.
- Real-time assistance during live play. There are no features for reading
  poker clients, screen capture, overlays or automated play.
- Multiway postflop solving (three or more players after the flop).
- Neural networks, GPUs or machine-learning dependencies in the core.
- Other poker variants such as Pot-Limit Omaha, short deck or limit games.

## Responsible use

The project is for study and training. Real-time assistance during play
breaches the rules of virtually all poker sites.

## Getting started

Install Rust with [rustup](https://rustup.rs). The toolchain version is pinned
in `rust-toolchain.toml` and is installed on first use.

```sh
cargo build --workspace
cargo test --workspace --all-features
```

The crate `reisko` re-exports the library crates as modules, so an
application needs one dependency. Until the crates are published, it is a
dependency on this repository:

```toml
[dependencies]
reisko = { git = "https://github.com/brmnl/reisko" }
```

The crate has four short programs to start from:

```sh
# The push/fold game of two players with 10 big blinds each.
cargo run -p reisko --example push_fold

# A river subgame, solved to a target, with its exploitability.
cargo run -p reisko --example river

# The round before the flop for two players, with the equity model.
cargo run -p reisko --example preflop

# A small job solved into a pack, and a hand looked up in the pack and
# compared with the solver.
cargo run -p reisko --example pack
```

Their sources are in [crates/reisko/examples](crates/reisko/examples). The
documentation of the crate says what each part is for and which to start
with. Build and open it with `cargo doc -p reisko --no-deps --open`. The
[glossary](docs/GLOSSARY.md) explains the terms of the project.

The check commands for contributors are listed in [AGENTS.md](AGENTS.md).

## Command-line tool

The crate `reisko-cli` builds the command `reisko`. Its command `solve`
solves a single spot:

```sh
cargo build --release -p reisko-cli

# An all-in or fold game: two players with 10 big blinds each.
target/release/reisko solve pushfold --stacks 10,10

# A river subgame with a pot of 100 chips and 200 chips behind.
target/release/reisko solve postflop --board Ks7d4c3h2s --oop "KK,AQ" \
    --ip "AK,QQ" --pot 100 --stack 200

# The round before the flop: two players with 20 big blinds each.
target/release/reisko solve preflop --stack 2000
```

A result holds the settings, the strategy, the values and the
exploitability that was reached. `solve pushfold` and `solve postflop` print
JSON. `solve preflop` prints text, or JSON with `--json`. A postflop solve
checks the memory of its stored values against `--memory-limit` before it
starts.

The command `estimate` reads a job file, which describes one situation that
is solved on a set of flops and stored as one pack. It checks the job and
predicts its memory, its storage and its time on this machine. The commands
below use [docs/jobs/example.json](docs/jobs/example.json), a small job with
narrow ranges and four flops that solves in seconds:

```sh
target/release/reisko estimate docs/jobs/example.json --pretty
```

The command `generate` solves the flops of a job and writes the pack, with
progress on standard error. A run that was stopped goes on with `resume` and
gives the same pack, byte for byte:

```sh
target/release/reisko generate docs/jobs/example.json --out example.pack

# Only after a run that was stopped: its work directory is still there.
target/release/reisko resume example.pack.work
```

A large job can be divided across machines: `split` writes the job files of
its parts, each part is generated like every job, and `merge` puts their
packs together to the pack of one run, byte for byte:

```sh
target/release/reisko split docs/jobs/example.json --parts 2 --out-dir parts
target/release/reisko generate parts/example.part-1-of-2.json --out parts/1.pack
target/release/reisko generate parts/example.part-2-of-2.json --out parts/2.pack
target/release/reisko merge docs/jobs/example.json parts/1.pack parts/2.pack --out merged.pack
```

The command `iterate` solves preflop and the flops of its lines in turn: the
values of the flops depend on the ranges that the preflop strategy brings to
them, and the preflop strategy depends on these values. It keeps a pack for
every line and round in a directory, goes on from that directory after a
stop, hands out the mean of the preflop strategies of all rounds, and states
in every round what a best response gains against it. The loop has no proof
of convergence. The example is
[docs/jobs/iteration.json](docs/jobs/iteration.json), a small iteration with
two flops and two rounds that runs in under a minute:

```sh
target/release/reisko iterate docs/jobs/iteration.json --work iteration
```

`bench` measures the speed and the memory of the reference subgames and of
lookups in a pack on this machine. `bench --quick` takes less than a
minute.

Four commands check and show packs. `verify` checks the structure, the
hashes and the manifest of a pack and solves a sample of its flops again.
`inspect` shows the manifest or a decision on a flop, `coverage` lists the
flops that are solved and missing, and `diff` compares two packs:

```sh
target/release/reisko verify example.pack
target/release/reisko inspect example.pack --flop Ks7d4c --line check,bet
target/release/reisko coverage example.pack
target/release/reisko diff example.pack merged.pack
```

Four commands are the study functions on a pack. `evaluate` states the
frequency and the value of every action of a decision for a hand, and what a
selected action loses against the best one. `range` shows the range at a
decision, `report` adds a decision up over all flops, and `sample` draws
spots with a seed:

```sh
target/release/reisko evaluate example.pack --flop Ks7d4c --hand AhQh --line check --select bet:50
target/release/reisko range example.pack --flop Ks7d4c --line check
target/release/reisko report example.pack --line check
target/release/reisko sample example.pack --count 20 --seed 7 --max-gap 0.02
```

Every command lists its arguments with `--help`. The arguments, the exit
status, the format of a job file and the format of the results are described
in [docs/CLI.md](docs/CLI.md).

## Minimum supported Rust version

The minimum supported Rust version (MSRV) is 1.98. It is raised only in a minor
release, and each change is noted in the changelog.

Linux is the only supported and tested platform. macOS and Windows may work but
are not tested.

## Documentation

- [Product requirements document](docs/PRD.md)
- [Roadmap](docs/ROADMAP.md)
- [Benchmarks](docs/BENCHMARKS.md)
- [Command-line tool](docs/CLI.md)
- [Glossary](docs/GLOSSARY.md)
- [Decision records](docs/decisions/README.md)
- [Releasing](docs/RELEASING.md)
- [Changelog](CHANGELOG.md)
- [Security policy](SECURITY.md)

## License

Licensed under the Apache License, Version 2.0. See [LICENSE](LICENSE) or
<https://www.apache.org/licenses/LICENSE-2.0>.

## Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
licensed as above, without any additional terms or conditions.
