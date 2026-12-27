# Decision records

Decisions that shape the architecture or the public API are recorded here as
architecture decision records (ADRs) in the
[MADR 4.0](https://adr.github.io/madr/) format.

## Index

| No. | Decision | Status |
|---|---|---|
| [0001](0001-pure-core-crates.md) | Core crates are pure and do no I/O | accepted |
| [0002](0002-no-network-server.md) | The project ships a library and a CLI, not a network server | accepted |
| [0003](0003-packs-and-manifests.md) | Strategy data is stored in immutable packs with manifests | accepted |
| [0004](0004-live-turn-and-river-re-solving.md) | Packs store flop decisions; turn and river are re-solved live | accepted |
| [0005](0005-position-value-interface.md) | One interface supplies position values to all solvers | accepted |
| [0006](0006-permissive-dependencies-only.md) | Dependencies use permissive licenses only | accepted |
| [0007](0007-apache-2-0-license.md) | The project is licensed under Apache-2.0 | accepted |
| [0008](0008-msrv-policy.md) | The MSRV is the current stable release minus two | accepted |
| [0009](0009-generic-engine-and-postflop-solver.md) | The generic CFR engine and the postflop solver are separate crates | accepted |
| [0010](0010-pack-format.md) | The pack format, version 1 | accepted |
| [0011](0011-values-for-safe-re-solving.md) | Packs can hold the values that safe re-solving of the turn needs | accepted |
| [0012](0012-compact-storage-of-a-solve.md) | Compact storage of a solve uses 16-bit floats and shares per hand | accepted |
| [0013](0013-formats-of-the-command-line-tool.md) | The command-line tool reads and writes JSON with a schema number | accepted |
| [0014](0014-jobs-live-in-their-own-crate.md) | The description of a library job lives in its own crate | accepted |
| [0015](0015-arithmetic-that-is-the-same-on-every-platform.md) | Solvers use arithmetic that is the same on every platform | accepted |
| [0016](0016-limits-of-the-pack-format.md) | Pack format version 1 has limits that bound what a reader allocates | accepted |
| [0017](0017-packs-are-read-with-positioned-reads.md) | Packs are read with positioned reads, not through memory-mapped files | accepted |
| [0018](0018-live-solves-run-in-a-canonical-suit-order.md) | Live solves run in a canonical order of the suits | accepted |
| [0019](0019-format-numbers-count-from-the-first-release.md) | The numbers of the formats count from the first release | accepted |
| [0020](0020-values-for-safe-re-solving-are-a-setting-of-the-job.md) | The values for safe re-solving are a setting of the job, off by default | accepted |
| [0021](0021-speed-targets-refer-to-a-reference-game.md) | The speed targets refer to a reference game | accepted |
| [0022](0022-iteration-of-preflop-and-postflop.md) | Preflop and postflop are iterated by a command with packs between the rounds | proposed |
| [0023](0023-iterations-compute-with-32-bits.md) | An iteration of the postflop solver computes with 32 bits, and a solve predicts its checks | proposed |
| [0024](0024-a-line-of-one-player-stays-not-covered.md) | A line that the stored strategy takes with one player stays not covered | accepted |
| [0025](0025-a-fixed-check-interval-is-a-setting-of-the-job.md) | A fixed check interval is a setting of the job, written only if it is set | proposed |
| [0026](0026-the-memory-limit-counts-the-stored-values.md) | The memory limit of a solve counts its stored values | accepted |
| [0027](0027-sampled-showdown-equities-for-three-or-more-players.md) | Flops of three or more players are valued by sampled showdown equities | proposed |
| [0028](0028-a-line-through-the-equal-share-for-games-of-three-or-more-players.md) | Flops of a game of three or more players are valued along a line through the equal share | accepted |

## Adding a record

1. Copy [adr-template.md](adr-template.md) to `NNNN-short-title.md` with the
   next free number.
2. Fill in the context, the decision and the consequences. Keep it short.
3. Set the status to `proposed`. It becomes `accepted` when the pull request is
   merged.
4. Add a line to the index above.

A record is not edited after it is accepted, except to change its status. A
decision that replaces an older one gets a new record, and the older record's
status becomes `superseded by NNNN`.
