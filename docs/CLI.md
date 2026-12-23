# Command-line tool

The crate `reisko-cli` builds the command `reisko`. This page describes its
commands, its exit status, the format of job files, the work directory of a
job and the format of its results.

```sh
cargo build --release -p reisko-cli
target/release/reisko --help
```

`reisko --help` lists the commands. Every command lists its arguments and
their defaults with `--help`, and a short form with `-h`.

## Streams and exit status

- A result is written to standard output as JSON, on one line that ends with
  a line break. `--pretty` indents it.
- Messages are written to standard error. A failed command writes nothing to
  standard output.
- If the reader closes standard output early, the command ends quietly.

| Exit status | Meaning |
|---|---|
| 0 | Success. Also for `--help` and `--version`. |
| 1 | The spot or the job cannot be solved as given, a file cannot be read or written, a flop missed the target in a strict run, or the result could not be written. The message starts with `error:` and has one line. |
| 2 | The command line is invalid: an unknown or missing argument, or a value that cannot be read. The message names the argument. |

The same arguments give the same output on every run of `solve`. It reads
no clock and no file. Its only randomness is the seeded sample of deals of a
push/fold game of three or more players. `estimate` reads its job file, and
it reads the clock to time a few iterations unless `--no-calibration` is
given. Without the clock its output is the same on every run too.
`generate` and `resume` read the clock for the date of the generation,
unless `--date` is given, and for the times of the progress lines. The pack
and the report that they write do not depend on the clock.

`generate` and `resume` also write progress lines to standard error while
they run.

## `reisko solve pushfold`

Solves an all-in or fold game before the flop for two to nine players.

Every seat acts once, in the order of the stacks. A seat moves all-in or
folds. After an all-in a seat calls all-in or folds. The last two seats are
the small blind and the big blind. With two seats the first seat is the
small blind. If every seat before the big blind folds, the big blind wins
the pot without a decision.

A game of two players is solved exactly on the 169 hand classes. A game of
three or more players is solved on a seeded sample of deals. Its result
states the standard error of each value.

```sh
# Two players with 10 big blinds each.
reisko solve pushfold --stacks 10,10

# Three players, with an ante, on 100,000 sampled deals.
reisko solve pushfold --stacks 12,8,15 --ante 0.1 --deals 100000 --seed 1

# Two players of a tournament with a third player and three prizes.
reisko solve pushfold --stacks 10,10 --payouts 50,30,20 --other-stacks 20
```

| Argument | Default | Meaning |
|---|---|---|
| `--stacks <LIST>` | required | Stacks of the seats in the order in which they act, before blinds and antes are posted. Two to nine numbers separated by commas. |
| `--small-blind <CHIPS>` | 0.5 | Small blind, in the unit of the stacks. |
| `--big-blind <CHIPS>` | 1 | Big blind, in the unit of the stacks. |
| `--ante <CHIPS>` | 0 | Ante that every seat posts. |
| `--payouts <LIST>` | none | Prizes of a tournament, starting with first place. Without payouts a stack is worth its chips. With payouts it is worth its prize equity under the Independent Chip Model, and the values of the result are in the unit of the payouts. |
| `--other-stacks <LIST>` | none | Stacks of the tournament players who are not in the hand. Needs `--payouts`. A tournament has at most nine players in total. |
| `--target <SHARE>` | 0.000001 for two players, 0.01 for more | Target exploitability as a share of the blinds and antes. |
| `--max-iterations <COUNT>` | 10000 for two players, 200 for more | Largest number of iterations. |
| `--deals <COUNT>` | 50000 | Number of sampled deals, from 1 to 1,000,000. Only for three or more players. |
| `--seed <NUMBER>` | 0 | Seed of the sample of deals. Only for three or more players. |
| `--pretty` | off | Indent the JSON. |

Each stack must cover the big blind plus the ante. `--deals` and `--seed`
are rejected for two players, because that game is solved without a sample.

## `reisko solve postflop`

Solves a heads-up subgame that starts on the flop, the turn or the river.

The board has three cards for a flop, four for a turn and five for a river.
Later board cards are dealt as chance events. The ranges are in range
notation, such as `TT+,AKs,A5s-A2s,KQo:0.5` or `AsKs,QhJh`. A range with
spaces must be quoted in the shell. Hands that hold a board card are left
out.

```sh
# A river with the default bet sizes.
reisko solve postflop --board Ks7d4c3h2s --oop "KK,AQ" --ip "AK,QQ" \
    --pot 100 --stack 200

# A turn with one bet size, one raise size, rake and four threads.
reisko solve postflop --board Ks7d4c3h --oop "QQ+,AK" --ip "JJ-88,AQ" \
    --pot 60 --stack 180 --bet-sizes 0.5 --raise-sizes 1 --max-raises 1 \
    --rake 0.05 --rake-cap 3 --threads 4
```

| Argument | Default | Meaning |
|---|---|---|
| `--board <CARDS>` | required | Board cards, such as `Ks7d4c` or `"Ks 7d 4c"`. |
| `--oop <RANGE>` | required | Range of the player out of position, who acts first. |
| `--ip <RANGE>` | required | Range of the player in position, who acts last. |
| `--pot <CHIPS>` | required | Chips in the pot at the start. A whole number. |
| `--stack <CHIPS>` | required | Chips that each player has behind at the start. A whole number. |
| `--bet-sizes <LIST>` | 0.33,0.75 | Bet sizes of both players as shares of the pot, or `none`. |
| `--raise-sizes <LIST>` | 0.5,1 | Raise sizes of both players as shares of the pot after a call, or `none`. |
| `--oop-bet-sizes <LIST>`, `--oop-raise-sizes <LIST>` | as for both | Sizes of the player out of position, in place of the sizes of both players. |
| `--ip-bet-sizes <LIST>`, `--ip-raise-sizes <LIST>` | as for both | Sizes of the player in position, in place of the sizes of both players. |
| `--max-raises <COUNT>` | 3 | Largest number of raises on a street. The first bet does not count. With 0, a bet can only be called or folded to. |
| `--no-all-in` | off | Do not add an all-in to the sizes of every bet and raise. |
| `--rake <RATE>` | 0 | Share of the pot that the house takes, from 0 to 1. |
| `--rake-cap <CHIPS>` | no cap | Largest rake in chips. Needs `--rake`. |
| `--target <SHARE>` | 0.003 | Target exploitability as a share of the starting pot. |
| `--max-iterations <COUNT>` | 1000 | Largest number of iterations. |
| `--memory-limit <SIZE>` | 1GiB | Largest memory of the solve. |
| `--threads <COUNT>` | 1 | Number of threads. The result does not depend on it. |
| `--root-only` | off | Print only the first decision. |
| `--pretty` | off | Indent the JSON. |

The sizes apply to every street. The other settings of the betting tree are
the defaults of `reisko-tree`:

- A bet or raise that puts in 67 percent or more of a player's remaining
  chips becomes an all-in.
- The smallest bet is one chip.
- On a later street the player out of position cannot bet into the player
  who made the last bet or raise of the street before. No bet or raise is
  assumed before the start of the subgame.
- A tree of more than 10,000,000 nodes is rejected.

The solve stops when the exploitability is at most the target, or at the
iteration limit. The exploitability is computed with an exact best response
every 10 iterations.

### Memory

A size is a number of bytes with an optional unit. `kB`, `MB` and `GB` count
in powers of 1,000. `KiB`, `MiB` and `GiB` count in powers of 1,024.

The memory of a solve is computed before it starts: 8 bytes for every
action, hand and board of every decision. A spot that needs more than the
limit is refused with exit status 1, and the message names the needed bytes:

```text
error: the solve needs 1535120 bytes, above the memory limit of 1000000 bytes; raise --memory-limit or use fewer sizes, fewer raises or narrower ranges
```

The betting tree itself is checked first. Its nodes are counted without
building it, and a tree whose nodes alone would exceed the limit, at an
estimated 128 bytes per node, is refused in the same way.

A river subgame is small. A flop subgame with wide ranges and raises can
need many gigabytes and hours. See [the benchmarks](BENCHMARKS.md).

## Job files

A job file describes what a library job solves: one situation that is solved
on a set of flops and stored as one pack. `reisko estimate`,
`reisko generate` and `reisko resume` work on a job.

A job file is a JSON object:

```json
{
  "schema": 1,
  "name": "button-vs-big-blind-100bb",
  "description": "The button raises to 2.5 big blinds and the big blind calls. 100 big blinds, 100 chips per big blind.",
  "ranges": {
    "out_of_position": "TT-22, AJs-A2s, KQs-K2s, Q4s+, J6s+, T6s+, 96s+, 85s+, 75s+, 64s+, 54s, AJo-A5o, K9o+, QTo+, JTo",
    "in_position": "22+, A2s+, K2s+, Q4s+, J6s+, T6s+, 96s+, 85s+, 75s+, 64s+, 54s, A2o+, K8o+, Q9o+, J9o+, T9o"
  },
  "pot": 550,
  "stack": 9750,
  "rake": { "rate": 0.05, "cap": 300 },
  "tree": {
    "max_raises": 1,
    "previous_aggressor": "in_position",
    "sizes": {
      "flop": {
        "out_of_position": { "bets": [0.33, 0.75], "raises": [1.0] },
        "in_position": { "bets": [0.33, 0.75], "raises": [1.0] }
      },
      "turn": {
        "out_of_position": { "bets": [0.75], "raises": [] },
        "in_position": { "bets": [0.75], "raises": [] }
      },
      "river": {
        "out_of_position": { "bets": [0.75], "raises": [] },
        "in_position": { "bets": [0.75], "raises": [] }
      }
    }
  },
  "flops": ["As Kd 2c", "7h 7d 2s", "Ts 9s 8s"],
  "solve": {
    "target": 0.005,
    "max_iterations": 500,
    "storage": "compact",
    "memory_limit": 8589934592,
    "threads": 4
  },
  "pack": { "frequency_bits": 8, "value_bits": 16 },
  "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
}
```

The fields `schema`, `name`, `ranges`, `pot`, `stack` and `data` are
required. Every other field has a default. An unknown field is an error, at
every level.

| Field | Default | Meaning |
|---|---|---|
| `schema` | required | The version of the job file format: 1. |
| `name` | required | The name of the job: 1 to 64 letters, digits, hyphens, underscores and periods, not starting with a period. |
| `description` | `""` | A free text for the situation, such as the preflop line. At most 1,000 characters. |
| `ranges.out_of_position` | required | The range of the player who acts first after the flop, in range notation. |
| `ranges.in_position` | required | The range of the player who acts last. |
| `pot` | required | Chips in the pot on the flop. A whole number. |
| `stack` | required | Chips that each player has behind on the flop. A whole number. |
| `rake.rate` | `0.0` | Share of the pot that the house takes, from 0 to 1. |
| `rake.cap` | `null` | Largest rake in chips. `null` is no cap. A cap needs a rate above 0. |
| `tree.max_raises` | `3` | Largest number of raises on a street. The first bet does not count. |
| `tree.all_in` | `true` | Whether an all-in is added to the sizes of every bet and raise. |
| `tree.all_in_threshold` | `0.67` | A bet or raise that puts in at least this share of a player's remaining chips becomes an all-in. Above 0 and at most 1. |
| `tree.min_bet` | `1` | The smallest bet and raise increment in chips. |
| `tree.donk_bets` | `false` | Whether the player out of position may bet into the player who made the last bet or raise of the street before. |
| `tree.previous_aggressor` | `null` | Who made the last bet or raise before the flop: `"out_of_position"`, `"in_position"` or `null` for nobody. It matters only without donk bets. |
| `tree.sizes.<street>.<player>.bets` | `[0.33, 0.75]` | Bet sizes as shares of the pot. `<street>` is `flop`, `turn` or `river`, and `<player>` is `out_of_position` or `in_position`. A list can be empty. |
| `tree.sizes.<street>.<player>.raises` | `[0.5, 1.0]` | Raise sizes as shares of the pot after a call. |
| `flops` | `"all"` | The flops: `"all"` for the 1,755 strategically distinct flops, or a list of flops such as `"As Kd 2c"`. |
| `solve.target` | `0.003` | Target exploitability of a flop as a share of the pot. |
| `solve.max_iterations` | `1000` | Largest number of iterations of a flop. |
| `solve.storage` | `"full"` | How the solver stores its numbers: `"full"`, or `"compact"` with about 55 to 65 percent of the memory and more time per iteration. |
| `solve.memory_limit` | `1073741824` | Largest memory of the solve of one flop in bytes. The default is 1 GiB. |
| `solve.threads` | `1` | Number of threads that work on a flop, from 1 to 1,024. `estimate` times its iterations with it. `generate` and `resume` use all cores or their `--threads` instead. The result of a solve does not depend on it. |
| `pack.frequency_bits` | `16` | Bits of a stored action frequency: 8 or 16. |
| `pack.value_bits` | `16` | Bits of a stored action value: 8 or 16. |
| `data.license` | required | The license of the data of the pack. |
| `data.generated_by` | required | Who generates the data. |

A size list that a job leaves out has the default sizes, also when the job
gives the list of the other player or of another street. The defaults of the
tree are those of `reisko-tree`, and the default target and iteration limit
are those of `reisko-postflop`.

A betting tree with fewer sizes on the turn and the river than on the flop
needs much less memory than the same sizes on every street. See
[the benchmarks](BENCHMARKS.md).

### Flops and ranges

A flop can be written with any suits and in any order. The job holds its
canonical form, in which the suits are renamed so that the flop is the first
of all flops that differ only by a renaming of suits: `"As Kd 2c"` becomes
`2cKdAh`. A pack stores one solution for all these flops. Two flops of a
list that have the same canonical form are an error.

For the same reason the ranges of a job must treat all suits alike. `AKs`
and `KQo:0.5` are accepted. A single hand such as `AsKs` is not, because it
would not mean the same after the suits are renamed. Use
`reisko solve postflop` for such a spot.

### What is checked

A job is checked in full before anything runs. A message names the file and
the field:

```text
error: jobs/button.json: ranges.in_position: cannot parse range token "AQx"
error: jobs/button.json: flops[4]: the flop is the same as flops[1] after the suits are renamed: 2cKdAh
error: jobs/button.json: solve.memory_limit: the flop 4c7dKh needs 9197776 bytes, above the limit of 9000000 bytes
error: jobs/button.json: the job file cannot be read: unknown field `time_limit`, expected one of `target`, `max_iterations`, `storage`, `memory_limit`, `threads` at line 8 column 42
```

These are rejected:

- a text that is not JSON, a missing or unknown field, a value of the wrong
  type, and a file of more than 1,048,576 bytes;
- a `schema` that this version does not read;
- a range that is not range notation, that does not treat all suits alike,
  or that has no hands left on a flop of the job, and two ranges of which no
  two hands can be dealt together on a flop;
- a flop that is not three different cards, an empty list of flops and a
  flop that is listed twice;
- a pot of 0, sizes that are not above 0 and at most 100 pots, an invalid
  rake, threshold or smallest bet, a cap without a rate, and a betting tree
  of more than 10,000,000 nodes;
- a target below 0, a limit of 0 and a precision other than 8 or 16 bits;
- a job whose largest flop needs more memory than `solve.memory_limit`.

The memory of a flop is 8 bytes for every action, hand and board of every
decision with the full storage. With the compact storage it is 4 bytes, plus
2 bytes for every hand and board of every decision. Without suit symmetry
there are 49 boards on the turn and 2,352 on the river. This gives an upper
bound for every flop without setting up its subgame. Only for a flop whose
bound is above the limit is the subgame set up, which gives the exact number
and can take up to a second per flop.

A betting tree that cannot fit with any ranges is rejected before it is
built: one whose nodes alone exceed the limit, at an estimated 128 bytes
each, and one whose solve would exceed it with a single hand for each player
and the most suit symmetry.

### The full job

The job with every default filled in is itself a job file. It parses to the
same job, and it is what the manifest of a pack records as its settings.
`reisko estimate` writes it as the field `job` of its result. Its flops are
in canonical form, and `"all"` stays `"all"`. Everything else is as it was
given.

## `reisko estimate`

Predicts the memory, the storage and the time of a job on this machine
before the job runs.

```sh
reisko estimate jobs/button.json --pretty

# Without timed iterations, for a machine where one iteration is too slow.
reisko estimate jobs/button.json --no-calibration
```

| Argument | Default | Meaning |
|---|---|---|
| `<JOB>` | required | The job file. |
| `--no-calibration` | off | Do not time iterations. The memory and the storage are still estimated. |
| `--calibration-iterations <COUNT>` | 2 | Iterations that are timed on each measured flop, from 1 to 1,000. |
| `--sample <COUNT>` | 2 | Flops of each flop type that are measured. |
| `--seed <NUMBER>` | 0 | Seed of the sample of flops. |
| `--iterations <LOW,HIGH>` | 190,370 | Assumed iterations of the solve of a flop. |
| `--pretty` | off | Indent the JSON. |

The job is read and checked as described above. Then:

- **Sample.** A job with at most ten flops is measured in full. Of a larger
  job, `--sample` flops of each flop type are measured, picked with the
  seed. The flop types are `rainbow` (three ranks in three suits),
  `two_tone`, `monotone`, `paired` and `trips`. Flops of one type have the
  same symmetries, so their solves are of a similar size. The other flops
  are extrapolated with the mean of their type. The result lists the flops
  that were measured.
- **Memory.** The subgame of each measured flop is set up, which gives the
  exact memory of its solve. The result also states the upper bound over
  all flops of the job. Flops are solved one at a time, so the largest flop
  decides.
- **Storage.** A pack holds, for every flop and every decision of the flop
  street, a block of frequencies and a block of values for all 1,176 hands,
  each with an entry in the index, plus a header and the manifest. Their
  lengths follow from the pack format and are the same for every flop. The
  length of the manifest is computed from the job with placeholders for the
  numbers that only a run knows, so it is close but not exact.
- **Time.** On each measured flop the given number of iterations and one
  check of the exploitability are timed, with the threads of the job. The
  time of a flop is then the iterations times the time of one, plus a check
  at the start and after every tenth iteration. How many iterations a
  target needs is not known before a solve, so the time is a range for the
  assumed `LOW` and `HIGH`, capped at the iteration limit of the job, and
  the time at the iteration limit. The default range is what the
  [benchmark subgames](BENCHMARKS.md) needed for a target of 0.3 percent of
  the pot. Give other numbers for another target. The flops are assumed to
  be solved one after another. The field `time.method` of the result says
  all this in words with the numbers that were used.

The calibration allocates the memory of one measured flop at a time, within
the memory limit of the job. With a large tree one iteration can take
minutes. `--no-calibration` skips it.

## `reisko generate`

Solves the flops of a job and writes a pack.

```sh
reisko generate jobs/button.json --out packs/button.pack

# In slices of 100 flops.
reisko generate jobs/button.json --out packs/button.pack --max-flops 100
reisko resume packs/button.pack.work --max-flops 100
```

| Argument | Default | Meaning |
|---|---|---|
| `<JOB>` | required | The job file. |
| `--out <PACK>` | required | The path of the pack to write. |
| `--work <DIR>` | `<PACK>.work` | The work directory. |
| `--date <DATE>` | today in UTC | The date of the generation as `YYYY-MM-DD`, which the manifest records. |
| `--threads <COUNT>` | all cores | Number of threads that work on a flop, from 1 to 1,024. It replaces `solve.threads` of the job. |
| `--max-flops <COUNT>` | no limit | Solve at most this number of flops in this run. |
| `--strict` | off | Fail and write no pack if a flop misses the target. |
| `--overwrite` | off | Replace the pack if it exists. |
| `--keep-work` | off | Keep the work directory after the pack is written. |
| `--pretty` | off | Indent the JSON. |

The job is read and checked in full before anything runs, including the
memory of its largest flop. A pack that exists is not replaced without
`--overwrite`. Then:

- **One flop at a time.** The flops are solved in the order of the job, each
  with all threads, so the memory of a run is that of one flop.
- **Checked and saved at once.** When a flop is solved, its strategy is
  checked: every frequency is from 0 to 1, the frequencies of every hand
  sum to one and every value is finite. The flop is then saved as a part in
  the work directory.
- **What is stored.** For every decision of the flop street, a block with
  the frequencies of the actions and a block with the values of the
  actions, for all 1,176 hands of the flop. A hand that is not in the range
  of the player who acts has the same frequency for every action and the
  value 0. The decision is named by its node number in the betting tree.
  The manifest records the ranges, so a reader can tell which hands were
  solved.
- **A flop that misses the target.** A flop that hits the iteration limit
  before it reaches the target is stored with the exploitability that it
  reached, and the run goes on. Its progress line, the summary, the result
  and the report name it. With `--strict` the run fails at the first such
  flop and writes no pack. The parts stay in the work directory, so a run
  without the flag can go on.
- **The pack.** When every flop has a part, the parts are put together to
  the pack. The manifest holds the full job as its settings, the version of
  the solver, the date, the exploitability of every flop as a share of the
  pot, the content hashes, and the license and origin of the job. The pack
  is read back in full before it is written. A report is written next to
  it, and the work directory is removed.

The pack depends only on the job, the date and the name of the job file. It
does not depend on the machine, on the number of threads, or on how many
runs it took. A job that was stopped and resumed gives the same pack, byte
for byte, as a job that ran through.

### Progress

Progress is written to standard error, one line when a flop is finished:

```text
tiny: 3 flops, 0 found in the work directory, 3 to solve with 2 threads
[1/3] 4c7dKh: 0.104 percent of the pot after 10 iterations in 0.2 s; worst so far 0.104 percent; about 0.3 s left
[2/3] 3c8d8h: 0.079 percent of the pot after 10 iterations in 0.1 s; worst so far 0.104 percent; about 0.1 s left
[3/3] 2c9cTc: 0.035 percent of the pot after 10 iterations in 0.1 s; worst so far 0.104 percent; about 0.0 s left
3 of 3 flops solved
wrote packs/tiny.pack with 87321 bytes and packs/tiny.pack.report.json
```

A line gives the exploitability that the flop reached, the worst
exploitability of all flops so far, and the time that the rest may take.
That time assumes that every flop that is left takes the mean time of the
flops of this run. The line of a flop that missed the target says
`above the target of ...`, and the summary lists these flops.

### The work directory

The work directory holds what a run needs to go on:

- `job.json`: the job with every default filled in.
- `state.json`: the name of the job file, the date of the generation and
  the version of the tool.
- `<flop>.part`: one file for every finished flop, such as `2cKdAh.part`. A
  part is a pack with the blocks of one flop. Its manifest holds the
  iterations and the exploitability that the solve reached.

Every file is written under a temporary name and renamed when it is
complete. A work directory can be copied to another machine.

`generate` does not touch a directory that exists. If it is the work
directory of the same job, the message says to go on with `reisko resume`.
If it holds another job, the message names that job.

### The report

The report `<PACK>.report.json` says what the solve of every flop reached:

```json
{
  "schema": 1,
  "kind": "report",
  "job": "tiny",
  "generated": "2026-12-23",
  "solver_version": "0.1.0",
  "target": 0.005,
  "max_iterations": 200,
  "flops": [
    {
      "flop": "4c7dKh",
      "iterations": 10,
      "exploitability_share": 0.0010440236189766387,
      "converged": true
    }
  ]
}
```

The flops are in the order of the job. `converged` is `false` for a flop
that missed the target. The manifest of the pack holds the exploitability of
every flop too. The number of iterations is only in the report, because the
manifest of the pack format has no place for it. The report holds no times,
so it is the same for a job that was resumed.

## `reisko resume`

Goes on with a job that was stopped, from its work directory.

```sh
reisko resume packs/button.pack.work
```

| Argument | Default | Meaning |
|---|---|---|
| `<WORK>` | required | The work directory of the job. |
| `--out <PACK>` | `<WORK>` without `.work` | The path of the pack to write. Needed if the name of the work directory does not end with `.work`. |
| `--threads`, `--max-flops`, `--strict`, `--overwrite`, `--keep-work`, `--pretty` | | As for `generate`. |

The job, the date and the name of the job file are read from the work
directory, so the job file is not needed again. Every part is checked in
full. A part that is damaged, that belongs to another flop or to another
job is reported and solved again. A flop that was being solved when a run
stopped starts again.

A job is finished by the same version of the tool that started it. A work
directory of another version is refused, because another version of the
solver could give other numbers.

## Result format

Every result is one JSON object. Its first field is `schema`, the version of
the format. This page describes version 1.

- The number rises when a field is removed or renamed, or when its meaning
  changes. A new field can be added without a new number, so a reader should
  ignore fields that it does not know. Job files count their `schema` on
  their own. Their number also rises when a default changes. See the
  [decision record](decisions/0013-formats-of-the-command-line-tool.md).
- Fields are always written in the order of this page. A field without a
  value is written as `null` and never left out.
- A number with a fraction is written with the shortest decimal form that
  reads back to the same 64-bit floating-point number. Whole numbers, such
  as chips of a postflop spot, counts and node numbers, are written without
  a fraction.

### Push/fold

```json
{
  "schema": 1,
  "kind": "pushfold",
  "settings": {
    "stacks": [10.0, 10.0],
    "small_blind": 0.5,
    "big_blind": 1.0,
    "ante": 0.0,
    "payouts": null,
    "other_stacks": [],
    "target": 1e-6,
    "max_iterations": 10000,
    "deals": null,
    "seed": null
  },
  "report": {
    "iterations": 170,
    "converged": true,
    "pot_value": 1.5,
    "exploitability": 1.1574743089666369e-6,
    "exploitability_share": 7.716495393110912e-7,
    "values": [9.95462897612356, 10.045371023876408],
    "gains": [1.2619379160431496e-6, 1.0530107018901244e-6],
    "standard_errors": null
  },
  "hands": ["AA", "AKs", "AQs", "..."],
  "decisions": [
    { "seat": 0, "all_in": [], "action": "all_in", "frequencies": [1.0, 1.0, 1.0, "..."] },
    { "seat": 1, "all_in": [0], "action": "call", "frequencies": [1.0, 1.0, 1.0, "..."] }
  ]
}
```

The example is shortened where it shows `"..."`.

| Field | Meaning |
|---|---|
| `kind` | `"pushfold"`. |
| `settings` | The settings that the result depends on, with the defaults filled in. `payouts` is `null` when a stack is worth its chips. `deals` and `seed` are `null` for two players. |
| `report.iterations` | The number of iterations that were run. |
| `report.converged` | `true` if the target was reached. |
| `report.pot_value` | The value of the blinds and antes. With chips it is the small blind plus the big blind plus one ante per seat. With payouts it is the prize equity that winning them instead of giving them up is worth, as a mean over the two blinds. The target is a share of it. |
| `report.exploitability` | With two players the mean of the two gains. With more players the largest gain. In the unit of the values. |
| `report.exploitability_share` | `exploitability` divided by `pot_value`. The solve converged when it is at most the target. |
| `report.values` | For each seat, the expected value of its final stack when all seats follow the strategy: chips, or prize equity with payouts. With chips the values sum to the chips in play. |
| `report.gains` | For each seat, what it gains by switching to a best response while the others keep the strategy. |
| `report.standard_errors` | For each seat, the standard error of its value over the sampled deals. `null` for two players, whose values are exact. |
| `hands` | The names of the 169 hand classes, from `AA` to `22`. Every list of frequencies is in this order. |
| `decisions` | One entry for every seat and every set of earlier seats that are all-in. The big blind has no decision when no seat is all-in. |
| `decisions[].seat` | The seat that acts, counted from 0 in the order of the stacks. |
| `decisions[].all_in` | The seats that are all-in before it. |
| `decisions[].action` | What the frequencies count: `"all_in"` if no seat is all-in yet, and `"call"` otherwise. The rest of the time the seat folds. |
| `decisions[].frequencies` | For each hand class, how often the seat takes the action, from 0 to 1. |

For three or more players the gains and the exploitability are exact on the
sampled deals. On other deals they are larger, more so with few deals.

### Postflop

```json
{
  "schema": 1,
  "kind": "postflop",
  "settings": {
    "board": ["Ks", "7d", "4c", "3h", "2s"],
    "street": "river",
    "ranges": { "out_of_position": "KK,AQ", "in_position": "AK,QQ" },
    "pot": 100,
    "stack": 200,
    "sizes": {
      "out_of_position": { "bets": [0.33, 0.75], "raises": [0.5, 1.0] },
      "in_position": { "bets": [0.33, 0.75], "raises": [0.5, 1.0] }
    },
    "max_raises": 3,
    "all_in": true,
    "rake": 0.0,
    "rake_cap": null,
    "target": 0.003,
    "max_iterations": 1000
  },
  "report": {
    "iterations": 40,
    "converged": true,
    "exploitability": 0.2089165246369351,
    "exploitability_share": 0.002089165246369351,
    "values": { "out_of_position": 18.24198127203553, "in_position": 81.75801872796443 },
    "gains": { "out_of_position": 0.22349456154273994, "in_position": 0.19433848773113027 },
    "memory_bytes": 6512
  },
  "hands": {
    "out_of_position": [
      { "hand": "AsQs", "weight": 1.0, "value": -0.1717460185914794 },
      "..."
    ],
    "in_position": ["..."]
  },
  "decisions": [
    {
      "node": 0,
      "path": [],
      "player": "out_of_position",
      "pot": 100,
      "actions": [
        { "action": "check", "amount": null, "frequencies": ["..."], "values": ["..."] },
        { "action": "bet", "amount": 33, "frequencies": ["..."], "values": ["..."] },
        "..."
      ]
    },
    {
      "node": 1,
      "path": [{ "action": "check", "amount": null }],
      "player": "in_position",
      "pot": 100,
      "actions": ["..."]
    },
    "..."
  ]
}
```

The example is shortened where it shows `"..."`.

| Field | Meaning |
|---|---|
| `kind` | `"postflop"`. |
| `settings` | The settings that the result depends on. `street` follows from the number of board cards. `ranges` holds the notation as it was given. `rake_cap` is `null` without a cap. The memory limit and the number of threads are not listed, because the result does not depend on them. |
| `report.iterations` | The number of iterations that were run. |
| `report.converged` | `true` if the target was reached. |
| `report.exploitability` | The mean of the two gains, in chips. |
| `report.exploitability_share` | `exploitability` divided by the starting pot. |
| `report.values` | The expected result of each player in chips under the solved strategy. It counts from the start of the subgame and includes the starting pot. Without rake the two values sum to the starting pot. |
| `report.gains` | What each player gains in chips by switching to a best response. |
| `report.memory_bytes` | The memory that the solve allocated for its stored values. |
| `hands` | The hands of each player after the board cards are removed, in the order of every list of frequencies and values of that player. |
| `hands.*[].hand` | The two cards, such as `AsQs`. |
| `hands.*[].weight` | The weight of the hand in the range, above 0 and at most 1. |
| `hands.*[].value` | The expected result of the hand in chips, as an average over the hands of the other player that share no card with it. |
| `decisions` | The decisions of the starting street in the order of the betting tree, depth first. With `--root-only` only the first one. Decisions after a dealt card are not listed. |
| `decisions[].node` | The number of the node in the betting tree. The first decision is node 0. |
| `decisions[].path` | The actions that lead to the decision from the start. |
| `decisions[].player` | The player who acts: `"out_of_position"` or `"in_position"`. |
| `decisions[].pot` | The chips in the pot when the decision is reached. |
| `decisions[].actions[].action` | `"fold"`, `"check"`, `"call"`, `"bet"`, `"raise"` or `"all_in"`. |
| `decisions[].actions[].amount` | For a bet, its chips. For a raise and an all-in, the total chips of the player on this street after the action. `null` for a fold, a check and a call. |
| `decisions[].actions[].frequencies` | For each hand of the player who acts, how often it takes the action. The frequencies of a hand sum to 1 over the actions. A hand that never reaches the decision plays every action equally often. |
| `decisions[].actions[].values` | For each hand of the player who acts, the expected result in chips of taking the action and following the solved strategy afterward. It counts from the start of the subgame and includes the starting pot. |

The entries of a path have the fields `action` and `amount` with the same
meaning as those of an action.

### Estimate

```json
{
  "schema": 1,
  "kind": "estimate",
  "job": { "schema": 1, "name": "small", "...": "..." },
  "tree": {
    "nodes": 66,
    "decisions": { "flop": 6, "turn": 11, "river": 12 },
    "actions": { "flop": 14, "turn": 21, "river": 24 }
  },
  "flops": {
    "count": 3,
    "measured": 3,
    "seed": null,
    "types": [
      {
        "type": "rainbow",
        "count": 1,
        "measured": 1,
        "memory_bytes": 9197776,
        "seconds_per_iteration": 0.0811029575,
        "seconds_per_check": 0.087121782
      },
      "..."
    ],
    "measurements": [
      {
        "flop": "4c7dKh",
        "type": "rainbow",
        "hands": { "out_of_position": 18, "in_position": 22 },
        "memory_bytes": 9197776,
        "seconds_per_iteration": 0.0811029575,
        "seconds_per_check": 0.087121782
      },
      "..."
    ]
  },
  "memory": {
    "limit_bytes": 1073741824,
    "largest_measured_bytes": 9197776,
    "largest_measured_flop": "4c7dKh",
    "upper_bound_bytes": 10118416
  },
  "storage": {
    "frequency_bits": 16,
    "value_bits": 16,
    "blocks_per_flop": 12,
    "bytes_per_flop": 66432,
    "manifest_bytes": 1356,
    "pack_bytes": 200748
  },
  "time": {
    "calibrated": true,
    "calibration_iterations": 2,
    "threads": 1,
    "iterations": { "low": 190, "high": 200, "limit": 200 },
    "seconds": { "low": 36.115035305, "high": 38.006946209, "limit": 38.006946209 },
    "method": "Timed 2 iterations and one check of the exploitability with 1 thread on all 3 flops of the job. ..."
  }
}
```

The example is shortened where it shows `"..."`.

| Field | Meaning |
|---|---|
| `kind` | `"estimate"`. |
| `job` | The job with every default filled in. It is a valid job file. |
| `tree.nodes` | The number of nodes of the betting tree, which is the same for every flop. |
| `tree.decisions`, `tree.actions` | The decisions of each street and the sum of their actions. |
| `flops.count` | The number of flops of the job. |
| `flops.measured` | The number of flops that were measured. |
| `flops.seed` | The seed of the sample. `null` when every flop was measured. |
| `flops.types[].type` | `"rainbow"`, `"two_tone"`, `"monotone"`, `"paired"` or `"trips"`. Only types that the job has are listed. |
| `flops.types[].count` | The number of flops of the type in the job. |
| `flops.types[].measured` | The number of them that were measured. |
| `flops.types[].memory_bytes` | The mean memory of the measured flops of the type. |
| `flops.types[].seconds_per_iteration`, `seconds_per_check` | The mean time of one iteration and of one check of the exploitability on the measured flops of the type. `null` without calibration. |
| `flops.measurements[]` | Each measured flop in the order of the job, with its type, the hands of each player that hold no card of the flop, the memory of its solve and the times that were measured. |
| `memory.limit_bytes` | The memory limit of the job. |
| `memory.largest_measured_bytes`, `largest_measured_flop` | The largest memory among the measured flops and its flop. |
| `memory.upper_bound_bytes` | The largest upper bound over all flops of the job. No flop needs more. |
| `storage.frequency_bits`, `storage.value_bits` | The precision of the pack. |
| `storage.blocks_per_flop` | The number of blocks of one flop: two for every decision of the flop street. |
| `storage.bytes_per_flop` | The bytes of these blocks and of their entries in the index. |
| `storage.manifest_bytes` | The length of the manifest, close but not exact. |
| `storage.pack_bytes` | The size of the pack: the header of 96 bytes, the bytes of all flops and the manifest. |
| `time.calibrated` | `false` with `--no-calibration`. |
| `time.calibration_iterations` | The iterations that were timed on each measured flop. 0 without calibration. |
| `time.threads` | The threads of the job, which the calibration used. |
| `time.iterations` | The assumed iterations of a flop: `low` and `high` as given, capped at the iteration limit of the job, and `limit`, the iteration limit. |
| `time.seconds` | The time of the whole job in seconds for each of the three numbers of iterations. `null` without calibration. |
| `time.method` | How the time was estimated, in words. |

The times are those of the machine at the moment of the calibration. A
machine that does other work at the same time gives longer times.

### Generate and resume

```json
{
  "schema": 1,
  "kind": "generate",
  "job": "tiny",
  "complete": true,
  "work": null,
  "pack": "packs/tiny.pack",
  "report": "packs/tiny.pack.report.json",
  "pack_bytes": 87321,
  "threads": 2,
  "flops": {
    "count": 3,
    "solved": 3,
    "solved_in_this_run": 3,
    "missed_target": 0,
    "missed": []
  },
  "exploitability_share": {
    "target": 0.005,
    "worst": 0.0010440236189766387,
    "mean": 0.0007288023227469499
  }
}
```

| Field | Meaning |
|---|---|
| `kind` | `"generate"`, also for `resume`. |
| `job` | The name of the job. |
| `complete` | `true` if every flop is solved and the pack is written. `false` after a run that `--max-flops` stopped. |
| `work` | The path of the work directory. `null` when it was removed. |
| `pack`, `report` | The paths of the pack and of its report. `null` while the job is not complete. |
| `pack_bytes` | The size of the pack. `null` while the job is not complete. |
| `threads` | The number of threads of this run. |
| `flops.count` | The number of flops of the job. |
| `flops.solved` | The number of flops that are solved, in this run or before. |
| `flops.solved_in_this_run` | The number of flops that this run solved. |
| `flops.missed_target` | The number of solved flops that missed the target. |
| `flops.missed` | These flops, in the order of the job. |
| `exploitability_share` | The target of the job, and the worst and the mean exploitability of the solved flops, as shares of the pot. `null` while no flop is solved. |

The paths are written as they were given.
