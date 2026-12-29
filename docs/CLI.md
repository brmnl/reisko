# Command-line tool

The crate `reisko-cli` builds the command `reisko`. This page describes its
commands, its exit status, the format of job files, the work directory of a
job, the parts of a job, the iteration of preflop and postflop, the checks
of a pack, the study commands and the format of its results.

```sh
cargo build --release -p reisko-cli
target/release/reisko --help
```

`reisko --help` lists the commands. Every command lists its arguments and
their defaults with `--help`, and a short form with `-h`.

## Streams and exit status

- A result is written to standard output as JSON, on one line that ends with
  a line break. `--pretty` indents it.
- `verify`, `inspect`, `coverage`, `diff`, `bench`, `iterate` and
  `solve preflop` write text for people, and so do the study commands
  `evaluate`, `range`, `report` and `sample`. With `--json` or `--pretty`
  they write JSON like the other commands.
- Messages are written to standard error. A failed command writes nothing to
  standard output. The one exception is `verify`: its result says what is
  wrong with a pack, so it is written also when the pack fails.
- If the reader closes standard output early, the command ends quietly.
- A message about a file that is refused quotes at most 200 characters of
  the file: of a state file, of a report, and of the solver version and the
  date of a manifest.

| Exit status | Meaning |
|---|---|
| 0 | Success. Also for `--help` and `--version`. |
| 1 | The spot or the job cannot be solved as given, a file cannot be read or written, a flop missed the target in a strict run, a pack is not valid, or the result could not be written. The message starts with `error:` and has one line. |
| 2 | The command line is invalid: an unknown or missing argument, or a value that cannot be read. The message names the argument. |

The same arguments give the same output on every run of `solve`. It reads
no clock and no file. Its only randomness is seeded: the sample of deals of a
push/fold game or a preflop tree of three or more players, and the deals with
which the model values a flop of three or more players. `estimate` reads its job file, and
it reads the clock to time a few iterations unless `--no-calibration` is
given. Without the clock its output is the same on every run too.
`generate` and `resume` read the clock for the date of the generation,
unless `--date` is given, and for the times of the progress lines. The pack
and the report that they write do not depend on the clock. `bench` reads
the clock to time its cases. The clock is read in this crate only: the
solver crates use none.

`generate` and `resume` also write progress lines to standard error while
they run. So does `iterate`, which reads the clock for the date of its
first start, unless `--date` is given, and for the times of these lines.
Its result does not depend on the clock.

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
| `--deals <COUNT>` | by the number of players | Number of sampled deals, from 1 to 1,000,000. Only for three or more players. The default is 50,000 for 3 players, 100,000 for 4, 200,000 for 5 and 400,000 for 6 to 9. |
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
| `--check-interval <COUNT>` | predicted checks | Check the exploitability every `COUNT` iterations, at least 1, in place of the predicted checks. |
| `--memory-limit <SIZE>` | 1GiB | Largest memory of the stored values of the solve. See [memory](#memory). |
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
at some of the multiples of 10 iterations: at the start, then at distances
that at most double, half the way to where the last check predicts the
target, and every 10 iterations once a check finds the exploitability
within two and a half times the target. Every solve that was measured ends
where it ends with a check every 10 iterations. The documentation of
`SolveOptions` in `reisko-postflop` has the rule and how late a solve can
end, and the [benchmarks](BENCHMARKS.md#checks-of-the-exploitability) have
what was measured.

`--check-interval <COUNT>` asks for a fixed interval in place of these
predicted checks. The exploitability is then computed at every multiple of
`COUNT` iterations, which includes the start, and at the iteration limit.
The solve ends at the first of these checks that finds the exploitability
at most the target. A count of 0 is refused. With a count above the
iteration limit the solve is checked at its start and at its limit only.

- The predicted checks have no bound for a solve whose exploitability is at
  most the target at one multiple of 10 iterations and above it again at
  the next: they can miss that iteration and end the solve later. A check
  every 10 iterations ends the solve there.
- A check costs about as much as one and a half iterations, so a short
  interval costs time. A solve with `--check-interval 1` ends at the first
  iteration that reaches the target, and it makes a check after every
  iteration.
- A solve with `--check-interval 10` runs the same iterations as the solve
  with predicted checks. Where both end at the same iteration, their
  results are the same in every number.

The field `settings.check_interval` of the result states the schedule: the
count, or `null` for predicted checks. A [job file](#job-files) has the
same setting as `solve.check_interval`.

A solve that its iteration limit ends before the exploitability is at most
the target is no failure. The result is written, its `report.converged` is
`false`, and the exit status is 0. One line on standard error says so, with
the limit, the exploitability that was reached and the target:

```text
warning: the solve ended at its limit of 1000 iterations with an exploitability of 0.000264 percent of the pot, above the target of 0.000100 percent; the result is written and says so with converged: false
```

More iterations do not reach every target. The numbers of an iteration have
32 bits, and the exploitability of a solve has a floor that depends on the
game: see [the benchmarks](BENCHMARKS.md#where-32-bits-stop). A solve that
reaches its target writes nothing to standard error.

### Memory

A size is a number of bytes with an optional unit. `kB`, `MB` and `GB` count
in powers of 1,000. `KiB`, `MiB` and `GiB` count in powers of 1,024.

The limit counts the stored values of a solve: 8 bytes for every action,
hand and board of every decision. They are computed before the solve
starts. A spot whose stored values need more than the limit is refused with
exit status 1, and the message names their bytes:

```text
error: the solve needs 1535120 bytes, above the memory limit of 1000000 bytes; raise --memory-limit or use fewer sizes, fewer raises or narrower ranges
```

The betting tree itself is checked first. Its nodes are counted without
building it, and a tree whose nodes alone would exceed the limit, at an
estimated 128 bytes per node, is refused in the same way.

The limit does not count what a solve holds on top of its stored values:

- the subgame itself, with the prepared showdowns of both players for every
  set of five board cards: up to 48 sets for a turn and 1,176 for a flop;
- the working memory of the iterations: a stack of numbers for every
  thread, and the values below every first dealt card for all lines of the
  starting street at once;
- the working memory of a check of the exploitability, which a check
  allocates and frees.

The working memory grows with `--threads` and with the lines of the starting
street. A job has no number of threads, and its limit is checked when the
job is read, so a limit that counted the working memory would accept a job
on one machine and refuse it on another.

Against the stored values of a large subgame this memory is small, and
against those of a small one it is not. The largest memory that the process
held, less the stored values, as `reisko bench` measured it on one machine
for the [reference game](BENCHMARKS.md#the-reference-game):

| Subgame | Stored values | On one thread | On four threads |
|---|---|---|---|
| The river | 0.2 MiB | 5.7 to 6.1 MiB | 6.2 to 6.6 MiB |
| The turn | 39.9 MiB | 10.5 to 11.4 MiB | 11.2 to 13.8 MiB |
| The flop without raises | 1,428.7 MiB | 38.0 to 39.0 MiB | 39.4 to 40.8 MiB |

These numbers include the memory of the process itself, which the row of
the river shows. A machine or a container with a budget for the whole
process needs this room above the limit. The same holds for
`solve.memory_limit` of a job file and for `--memory-limit` of `verify`,
`evaluate` and `bench`.
[The benchmarks](BENCHMARKS.md#memory-on-top-of-the-stored-values) have the
runs and their conditions.

A river subgame is small. A flop subgame with wide ranges and raises can
need many gigabytes and hours. See [the benchmarks](BENCHMARKS.md).

## `reisko solve preflop`

Solves the round before the flop for two to nine players.

The betting tree is built from the table and the raise sizes. A player who
faces a bet folds, calls or raises. Seats are in the order in which they
act: with three or more players the first seat is the one after the big
blind, and the last two seats are the small blind and the big blind. With
two players the first seat is the small blind.

A tree of two players is solved on the 169 hand classes, and the result
states its exploitability. A tree of three or more players is solved on a
seeded sample of deals. Such a game can have many equilibria, so the result
states what each seat could gain by deviating.

```sh
# Two players with 20 big blinds each.
reisko solve preflop --stack 2000

# The decision of the big blind after a raise, as JSON.
reisko solve preflop --stack 2000 --line raise --json

# Three players with unequal stacks on 20,000 sampled deals, with four threads.
reisko solve preflop --stacks 1500,2500,4000 --deals 20000 --seed 1 --threads 4
```

| Argument | Default | Meaning |
|---|---|---|
| `--stack <CHIPS>` | required | The stack of every seat in chips, before blinds and antes are posted. In place of `--stacks`. |
| `--stacks <LIST>` | required | The stacks of the seats in the order in which they act. Two to nine whole numbers separated by commas. In place of `--stack`. |
| `--players <COUNT>` | 2, or the number of stacks | The number of players, from 2 to 9. |
| `--small-blind <CHIPS>` | 50 | The small blind in chips. |
| `--big-blind <CHIPS>` | 100 | The big blind in chips. |
| `--ante <CHIPS>` | 0 | The ante that every seat posts. |
| `--straddle <CHIPS>` | none | A straddle that the first seat posts. It is larger than the big blind and needs three or more players. The first seat then acts last. |
| `--limp` | off | Allow a call of the big blind before anyone has raised. |
| `--open-sizes <LIST>` | 2.5 | The sizes of an open raise, as multiples of the bet that is raised. Numbers above 1 and of at most 1,000 separated by commas, or `none`. An open of 2.5 over a big blind of 100 is a raise to 250. |
| `--three-bet-sizes <LIST>` | 3 | The sizes of a 3-bet, in the same form. |
| `--four-bet-sizes <LIST>` | 2.3 | The sizes of a 4-bet. After a 4-bet the only raise is an all-in. |
| `--per-caller <NUMBER>` | 1 | What a raise grows by for every player who already called, as a multiple of the bet that is raised, from 0 to 1,000. |
| `--no-all-in` | off | Do not offer an all-in next to the sized raises at every decision. A sized raise that the stack does not cover is an all-in in any case. |
| `--max-nodes <COUNT>` | 2000000 | The largest number of nodes of the tree. A larger tree is refused. |
| `--payouts <LIST>` | none | Prizes of a tournament, starting with first place. With payouts a stack is worth its prize equity under the Independent Chip Model, and the values of the result are in the unit of the payouts. |
| `--other-stacks <LIST>` | none | Stacks of the tournament players who are not in the hand, in chips. Needs `--payouts`. |
| `--position-edge <SHARE>` | 0 | A setting of the model for a flop of two players: the share of the equity that the player out of position gives up, from 0 to 1. With three or more players it comes on top of the position shift of [the line](#the-line-of-three-or-more-players). |
| `--rake <RATE>` | 0 | A setting of the model: the share of a pot that reaches the flop that the house takes, from 0 to 1. |
| `--rake-cap <CHIPS>` | no cap | The largest rake in chips. Needs `--rake`. |
| `--target <BLINDS>` | 0.001 for two players, 0.01 for more | The target in big blinds: the exploitability for two players, and the largest gain of a seat from deviating for more. |
| `--max-iterations <COUNT>` | 5000 for two players, 300 for more | Largest number of iterations. |
| `--deals <COUNT>` | 50000 | Number of sampled deals. Only for three or more players. |
| `--seed <NUMBER>` | 0 | Seed of the sample of deals that the tree is solved on. Only for three or more players. The deals with which the model values a flop of three or more players do not depend on it. |
| `--threads <COUNT>` | 1 | Number of threads, from 1 to 1,024. The result does not depend on it. Only for three or more players. |
| `--memory-limit <SIZE>` | 2GiB | Largest memory of the solve, as a number of bytes with an optional unit as for `solve postflop`. A solve that needs more is refused before it starts. Only for three or more players. The limit covers the tables of the solver and its deals. It does not cover the table of 17 MB that the model keeps for flops of three or more players. |
| `--line <ACTIONS>` | none | Show the decision after these actions and no other. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

The raise sizes are those of every seat. The library takes sizes per seat,
and this command does not offer that yet. `--deals`, `--seed`, `--threads`
and `--memory-limit` are rejected for two players, whose solver does not
use them. A table that is not valid, a tree above `--max-nodes` and a solve
above `--memory-limit` are reported in one line, with the exit status 1.

### Lines that reach the flop

A line ends with a fold, with a showdown after an all-in, or on the flop. A
fold and a showdown are settled exactly. A flop is valued by the equity
model of `reisko-values`. The model starts from the share of the pot that a
hand wins at a showdown against the ranges of the other players, with the
settings `--position-edge`, `--rake` and `--rake-cap`. This is a model and
not a solution.

With two players a hand gets this showdown share, and the model knows
nothing of the betting after the flop, in which strong ranges and position
win more than their equity. With three or more players the model moves the
share along [a line](#the-line-of-three-or-more-players) that stands for
that betting.

For a flop of two players the share is exact. For a flop of three or more
players the model samples it: 1,000 deals for each player of the flop,
drawn from the ranges of the others with a fixed seed. The same command
gives the same result on every machine and with any number of threads.
With all hands in every range, a sampled share is 0.013 to 0.014 from a
reference with 100,000 deals, on average over the hand classes and eight
seeds, and 0.07 at most, for 3, 6 and 9 players. A hand class whose cards
the other players hold, and any class against many players with narrow
ranges, rests on fewer deals and has a larger error. The documentation of
`EquityModel` in `reisko-values` has the numbers, and the
[benchmarks](BENCHMARKS.md#the-equity-model-for-three-or-more-players) state
what the sample costs. The command has no option for the number of these
deals or for their seed yet. The library has both.

### The line of three or more players

A showdown share says what a hand wins if all five cards come for free. A
player who closes the betting of a pot of three then calls with nearly
every hand. So with three or more players the model moves the showdown
share of every hand class along a line through the equal share of the pot,
which is one third in a pot of three and one half in a pot of two
([decision record 0028](decisions/0028-a-line-through-the-equal-share-for-games-of-three-or-more-players.md)):

```text
depth = smallest stack behind / pot
k     = 0.5 * depth / (depth + 0.15)
d     = 0.05 * depth / (depth + 1.0)
seat  = 2 * place / (players - 1) - 1
share = showdown share + k * (showdown share - 1 / players) + d * seat
```

The result is limited to 0 and 1. `players` are the players of the pot, and
`place` counts them from 0 for the first to act after the flop, so `seat`
is -1 for the first and 1 for the last. The result is a share of the pot
after the rake, and the depth is counted with the pot before the rake.
With unequal stacks every pot of a flop is valued on its own: the depth of
a side pot is the smallest stack that its players have behind over the
amount of that side pot, not over all chips of the hand.

- A hand class above the equal share gets more than its showdown share, and
  a class below it gets less. The slope is 0.5.
- The last seat gains 0.05 of the pot and the first seat loses 0.05.
- Both fade with a short stack behind. A pot with a player who is all-in is
  valued at the showdown share.
- Every flop of a game of three or more players is on the line, also a flop
  of two players after a fold. One game is valued by one rule.
- A game of two players is not on the line. Its result is the same bytes as
  before the line existed.

The line is fitted to solved flops of two players. No solver for three or
more players after the flop exists in the project, so its use here is an
extrapolation that cannot be checked. The strategies follow the slope
closely.

What the line does to `reisko solve preflop --players 3 --stack 10000`,
with the seeds 0, 1 and 2 of the deals, as shares of all 1,326 hands:

| | Showdown shares alone | On the line |
|---|---|---|
| The big blind folds to a raise of the button and a call of the small blind | 3.0, 4.1 and 2.0 percent | 37.0, 41.0 and 41.3 percent |
| The big blind folds to a raise of the button after a fold of the small blind | 0.0, 0.1 and 0.0 percent | 48.5, 49.9 and 47.7 percent |
| The first seat raises | 34.5, 30.6 and 32.5 percent | 45.0, 43.1 and 43.5 percent |
| The small blind calls a raise of the button | 32.3, 29.9 and 32.8 percent | 18.9, 19.9 and 19.7 percent |

A test of `reisko-preflop` pins the two folds of the seed 0 on the line in
a range. Every other number of the table was measured once and is not
pinned by a test: the column "showdown shares alone" with the command
before the line, and on the line the seeds 1 and 2 and the rows of the
first seat and of the small blind.

The values that a solve reports for the seats are counted on the deals
that the strategy was fitted to, and they are optimistic. With three
players at 100 big blinds the seats win 0.04 big blinds a hand together,
where a game that pays out every pot exactly sums to zero. Decision record
0028 has the measurement.

The command has no option for the slope and the position shift yet, and
the settings of a result do not state them. The library has both:
`EquityModel::with_slope` and `EquityModel::with_position_shift`.

The result says how the ends of the lines were valued: the numbers of
lines that are exact, solved and modeled, and one word for the flops.
`none` means that no line reaches the flop, as in a tree with all-in and
fold only. `modeled` means that the flops are valued by the model. The
exploitability and the gains of a result are exact within the model.
Values from a library of packs are not offered by this command yet.

### The text

```text
table: 2 players, stacks 2000 2000, blinds 50/100
raises: open 2.5, 3-bet 3, 4-bet 2.3, 1 per caller; all-in on, limping off
tree: 23 nodes, 8 decisions; the lines end in 8 folds, 4 showdowns and 3 flops
solver: the 169 hand classes; 50 iterations, target of 0.001 big blinds reached
values by seat in chips: -12.843 12.843
gains from deviating by seat: 0.091 0.067; exploitability, the mean of the two gains: 0.079
leaves: 12 exact, 0 solved, 3 modeled; the flops are valued by the equity model, which is a model and not a solution
decisions: for each action the share of all hands that take it, and the hand classes that take it more than half of the time
node 0, line -: seat 0 acts, pot 150
  fold          48.0 percent  J4s-J2s, T6s-T2s, 95s-92s, 85s-82s, 75s-72s, 64s-62s, 52s+, 42s+, 32s, Q4o-Q2o, J7o-J2o, T8o-T2o, 92o+, 82o+, 72o+, 62o+, 52o+, 42o+, 32o
  raise:250     31.3 percent  66+, A9s+, K2s+, QTs+, Q8s-Q2s, J7s-J5s, KTo-K2o, QTo-Q5o, J9o-J8o
  all_in:2000   20.7 percent  55-22, A8s-A2s, Q9s, J8s+, T7s+, 96s+, 86s+, 76s, 65s, A2o+, KJo+, QJo, JTo, T9o
7 more decisions are not shown; show one with --line, such as --line raise:250, or all of them with --json
```

- A value is what a seat wins or loses per hand on average, in chips, or
  in prize equity with `--payouts`. A gain is what a seat could win more by
  switching to its best strategy while the others keep theirs.
- An action is written as in a line: `fold`, `check`, `call`, `raise:250`
  or `all_in:2000`. The number is the chips that the bet of the player
  totals after the action.
- For each action the text states the share of all 1,326 hands that take
  it, and in range notation the hand classes that take it more than half
  of the time. A class that mixes three actions evenly is in no range. The
  JSON has the frequency of every action for every class.
- A tree can have many decisions. The text shows the decisions that only
  folds lead to: the first decision of every seat but the last one to act.
  If every other seat folds, the last seat wins the pot and has no
  decision. The last line of the text says how many decisions are not
  shown. `--line` shows one other decision, and `--json` writes all of
  them.

A line for `--line` is the actions from the start of the hand, separated by
commas. The chips of a raise or an all-in are needed only if the decision
has more than one such action.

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
    "memory_limit": 8589934592
  },
  "pack": { "frequency_bits": 8, "value_bits": 16 },
  "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
}
```

The fields `schema`, `name`, `ranges`, `pot`, `stack` and `data` are
required. Every other field has a default. An unknown field is an error, at
every level.

The file [jobs/example.json](jobs/example.json) is a small job to try the
commands on. It has narrow ranges, four flops and a small tree, and it
solves in seconds. The commands of the readme use it.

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
| `solve.check_interval` | `null` | When the exploitability of a flop is checked. `null` is the default schedule of predicted checks. A whole number of at least 1 is a fixed interval: a check at every multiple of that number of iterations, as with `--check-interval` of [`reisko solve postflop`](#reisko-solve-postflop). See [the schedule of the checks](#the-schedule-of-the-checks). |
| `solve.storage` | `"full"` | How the solver stores its numbers: `"full"`, or `"compact"` with about 55 to 65 percent of the memory and more time per iteration. |
| `solve.memory_limit` | `1073741824` | Largest memory of the stored values of the solve of one flop, in bytes. The default is 1 GiB. A solve holds working memory on top, which the limit does not count: see [memory](#memory). |
| `pack.frequency_bits` | `16` | Bits of a stored action frequency: 8 or 16. |
| `pack.value_bits` | `16` | Bits of a stored action value: 8 or 16. |
| `pack.turn_values` | `false` | Whether the pack also holds the values of the hands at the start of the turn, which a safe re-solve of the turn needs. They are stored with the bits of `pack.value_bits` and make the pack many times larger. See [the values at the start of the turn](#the-values-at-the-start-of-the-turn). |
| `data.license` | required | The license of the data of the pack. |
| `data.generated_by` | required | Who generates the data. |

Sizes, the all-in threshold and the rake rate with up to six decimals are
multiplied with chips as decimal numbers: 0.7 of a pot of 45 is 31.5 and
gives a bet of 32. A number with more decimals, such as a third written as
0.3333333333333333, is multiplied as a binary number.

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
error: jobs/button.json: the job file cannot be read: unknown field `time_limit`, expected one of `target`, `max_iterations`, `check_interval`, `storage`, `memory_limit` at line 8 column 42
error: jobs/button.json: ranges: expected an object with named fields
```

A message quotes a bounded part of the input. A control character in such
a part is written as its escape sequence, such as `\u{1b}` or `\n`, so
that a job file cannot steer the terminal that shows the message.

These are rejected:

- a text that is not JSON, a missing or unknown field, a value of the wrong
  type, and a file of more than 1,048,576 bytes;
- a list or another value in place of an object: the file itself,
  `ranges`, `rake`, `tree`, `tree.sizes` with its streets and their
  players, `solve`, `pack` and `data` are objects with named fields, and
  the values of a section in a list without their names are not read;
- a `schema` that this version does not read;
- a range that is not range notation, that does not treat all suits alike,
  or that has no hands left on a flop of the job, and two ranges of which no
  two hands can be dealt together on a flop;
- a flop that is not three different cards, an empty list of flops and a
  flop that is listed twice;
- a pot of 0, sizes that are not above 0 and at most 100 pots, a list of
  more than 16 sizes, an invalid
  rake, threshold or smallest bet, a cap without a rate, and a betting tree
  of more than 10,000,000 nodes;
- a target below 0, a limit of 0, a check interval of 0 and a precision
  other than 8 or 16 bits;
- a job whose largest flop needs more memory for its stored values than
  `solve.memory_limit`.

A job holds no number of threads. That number belongs to the machine that
solves the job, and `--threads` of `generate`, `resume`, `estimate` and
`verify` gives it. An earlier form of the job file had a field
`solve.threads`. A file with it is refused like every file with an unknown
field, and the message names `threads`: remove the field from the file. A
pack that an earlier form of the tool wrote holds such a job in its
manifest. The commands that read the job of a pack refuse it with the same
message, so such a pack has to be generated again. The `schema` of a job
file is still 1: no version was released with the field, and
[decision record 0019](decisions/0019-format-numbers-count-from-the-first-release.md)
says why the number does not rise for such a change.

The limit counts the stored values of a flop. They are 8 bytes for every
action, hand and board of every decision with the full storage. With the
compact storage they are 4 bytes, plus 2 bytes for every hand and board of
every decision. Without suit symmetry there are 49 boards on the turn and
2,352 on the river. This gives an upper bound for every flop without setting
up its subgame. Only for a flop whose bound is above the limit is the
subgame set up, which gives the exact number and can take up to a second per
flop. The working memory of a solve comes on top of the stored values and
is not counted: see [memory](#memory).

A betting tree that cannot fit with any ranges is rejected before it is
built: one whose nodes alone exceed the limit, at an estimated 128 bytes
each, and one whose solve would exceed it with a single hand for each player
and the most suit symmetry.

### The schedule of the checks

The solve of a flop computes its exploitability with an exact best response
at the checks of a schedule, and it ends at the first check that finds the
exploitability at most the target, or at the iteration limit. A job has one
of two schedules:

- Without `solve.check_interval`, or with `null`, the checks are predicted,
  as [`reisko solve postflop`](#reisko-solve-postflop) describes them. This
  is the default.
- With a whole number of at least 1, the exploitability is checked at every
  multiple of that number of iterations and at the iteration limit:

```json
"solve": { "target": 0.003, "max_iterations": 1000, "check_interval": 10 }
```

The two schedules can end the solve of a flop at different iterations, and
the pack then holds other numbers. So the schedule is a setting of the job
like the target:

- The manifest of a pack holds the job, and with it the interval. `inspect`
  shows it, and `diff` lists `solve.check_interval` among the settings that
  differ between two packs.
- The work directory of `generate` holds the full job, and every part
  records a checksum of it. `resume` reads the job from the work directory
  and takes no job file, so it goes on with the schedule that the job
  started with. A part of the job with another schedule is not a part of
  this job and is solved again, and `generate` refuses a work directory
  that holds the job with another schedule.
- `merge` refuses the pack of a part whose job has another schedule than
  the job that was given, and names the field.
- `verify` solves a flop again with the schedule of the job in the
  manifest.
- `estimate` counts a check after every interval of the job, and a check
  after every 10 iterations for a job with predicted checks, which is the
  most that such a solve makes.

The full job states the interval only if the job sets one. The full form of
a job with predicted checks is therefore the same text as before the field
existed, and so is the manifest of its pack. A version of the tool from
before the field refuses a job file and a pack with a fixed interval, and
names the field `check_interval`. It reads a pack of a job with predicted
checks as before.

### The values at the start of the turn

A pack holds the decisions of the flop. The turn and the river are solved
when they are asked for: see
[decisions of the turn and the river](#decisions-of-the-turn-and-the-river).
Such a solve is a safe re-solve only if the pack also holds what every hand
was worth at the start of the turn in the solution of the flop. A job asks
for these values with `pack.turn_values`:

```json
"pack": { "frequency_bits": 8, "value_bits": 16, "turn_values": true }
```

The setting is off by default, because the values take much more room than
the decisions. With it, the pack holds one more block for every line of the
flop that leads to the turn. The block has, for each of the 1,176 hands of
the flop, one value for each of the two players and each of the 49 turn
cards: 98 values, with the bits of `pack.value_bits`. A value is the best
response value of the hand at the start of the turn against the stored
strategy of the other player, in chips, with the chips that the player put
in on the flop counted back in. A hand outside the range of a player and a
hand that holds the turn card have the value 0.

Such a block has 230,520 bytes with 16 bits and 115,272 bytes with 8 bits,
whatever the job is. The pack of a job with three flops, four decisions on
the flop and three lines to the turn has 87,329 bytes without the values
and 2,162,296 bytes with them. `reisko estimate` states the size of a pack
with and without the values before anything is solved.

The manifest holds the job, so a pack states whether it carries the values.
`inspect` and `coverage` show it, and `verify` checks the values like every
other number of the pack. Every answer of a solve of the turn says whether
it is a safe re-solve with the values or a solve from the ranges alone.
[Decisions of the turn and the river](#decisions-of-the-turn-and-the-river)
says what a safe re-solve guarantees, with which slack, and what it does
not do.

A reader of a version that does not know this kind of block skips it, and
its lookups of decisions give the same numbers. The commands of such a
version refuse the pack, because its manifest holds a job with a field that
they do not know, and their message names the field.

### The full job

The job with every default filled in is itself a job file. It parses to the
same job, and it is what the manifest of a pack records as its settings.
`reisko estimate` writes it as the field `job` of its result. Its flops are
in canonical form, and `"all"` stays `"all"`. Everything else is as it was
given.

One field is not filled in: `solve.check_interval` is written only if the
job sets an interval. A full job without it has predicted checks. See
[the schedule of the checks](#the-schedule-of-the-checks).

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
| `--threads <COUNT>` | all cores | Number of threads of the timed iterations, from 1 to 1,024. Without it the command uses every logical processor that the process can use, as `generate` does, so the estimate is for the same number of threads. |
| `--iterations <LOW,HIGH>` | 190,370 | Assumed iterations of the solve of a flop. The time is computed exactly for counts up to 2^53, and a larger count is rounded to the nearest number that a 64-bit floating-point number can hold. |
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
  exact memory of the stored values of its solve. The result also states
  the upper bound over all flops of the job. Flops are solved one at a time,
  so the largest flop decides. The working memory of a solve comes on top
  and is not estimated: see [memory](#memory).
- **Storage.** A pack holds, for every flop and every decision of the flop
  street, a block of frequencies and a block of values for all 1,176 hands,
  each with an entry in the index, plus a header and the manifest. Their
  lengths follow from the pack format and are the same for every flop. The
  length of the manifest is computed from the job with placeholders for the
  numbers that only a run knows, so it is close but not exact. A job that
  asks for [the values at the start of the turn](#the-values-at-the-start-of-the-turn)
  has one more block for every line of the flop that leads to the turn.
  The result states the size of the pack with and without these values,
  whatever the job asks for.
- **Time.** On each measured flop the given number of iterations and one
  check of the exploitability are timed, with all cores or the number of
  `--threads`. The
  time of a flop is then the iterations times the time of one, plus a check
  at the start and after every tenth iteration, or after every interval of
  a job with `solve.check_interval`. A solve with predicted checks makes at
  most that many checks. How many iterations a
  target needs is not known before a solve, so the time is a range for the
  assumed `LOW` and `HIGH`, capped at the iteration limit of the job, and
  the time at the iteration limit. The default range is what the flop and
  the turn subgame with the default tree of [the benchmarks](BENCHMARKS.md)
  needed for a target of 0.3 percent of the pot. Give other numbers for another target. The flops are assumed to
  be solved one after another. The field `time.method` of the result says
  all this in words with the numbers that were used.

The calibration solves one measured flop at a time. It allocates the stored
values of the flop, which are within the memory limit of the job, and the
working memory of a solve on top. With a large tree one iteration can take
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
| `<JOB>` | required | The job file. Its name has 1 to 230 bytes and no control character or path separator, because the manifest of the pack records it. |
| `--out <PACK>` | required | The path of the pack to write. |
| `--work <DIR>` | `<PACK>.work` | The work directory. It is not at or below the path of the pack or of its report, and neither of them lies inside it. |
| `--date <DATE>` | today in UTC | The date of the generation as `YYYY-MM-DD`, which the manifest records. |
| `--threads <COUNT>` | all cores | Number of threads that work on a flop, from 1 to 1,024. Without it the command uses every logical processor that the process can use. A job file holds no number of threads. |
| `--max-flops <COUNT>` | no limit | Solve at most this number of flops in this run. |
| `--strict` | off | Fail and write no pack if a flop misses the target. |
| `--overwrite` | off | Replace the pack and its report if they exist. |
| `--keep-work` | off | Keep the work directory after the pack is written. |
| `--pretty` | off | Indent the JSON. |

The job is read and checked in full before anything runs, including the
memory of its largest flop. The name of the job file is checked next,
before any file is created. The path of the pack is checked before anything
runs too:

- A pack or a report `<PACK>.report.json` that exists is not replaced
  without `--overwrite`. Anything at the path counts as a file that
  exists, also a link that leads nowhere.
- Neither the path of the pack nor that of the report is a directory, and
  the directory of the pack exists.
- A file can be created next to the pack. For this the file with the
  longest name that a run can write there is created and removed again:
  `<PACK>.report.json.<number>.tmp`, with the number of the process. This
  name is up to 27 bytes longer than the name of the pack. If it does not
  fit into a file name of the file system, which has 255 bytes on most of
  them, the pack is refused here, before anything is solved. The file is
  created like every temporary file of a run: a file or a link of that
  name is removed first, and no link is followed.
- The work directory and the pack do not get in the way of each other.
  The work directory is not at or below the path of the pack or of its
  report, and neither of the two lies inside the work directory, under any
  name. `resume` checks the same for its work directory and its `--out`.
  The paths are compared as the file system resolves them when the command
  starts: the part of a path that exists with every link followed, and the
  rest as it is written. A path that goes up with `..` from a directory
  that does not exist is refused, because where it leads is known only
  when that directory is there. A link that is put into one of the paths
  later, while the command runs, is not seen by this check.
- When the pack is written at the end, a pack or a report that appeared in
  the meantime is not replaced without `--overwrite`, and nothing is
  written. The run then fails, and the work directory keeps the solved
  flops for `reisko resume`. This last check and the renaming of the file
  are two steps, so a file that appears between them is replaced.
- With `--overwrite`, the pack is written first. The report of the pack
  that was there is replaced or removed only when the new pack is in place,
  so a pack that could not be replaced keeps its report. If the new report
  cannot be written, the report of the replaced pack is removed, so that it
  does not stay next to the new pack. A run that is killed between the two
  files cannot do that: see below.

A file is written under a temporary name and renamed when it is complete.
A temporary name ends with the number of the process and `.tmp`, and the
temporary file is removed if writing fails.

- The pack and its report are written inside the work directory first, as
  `output.<number>.tmp`, and renamed to their paths. What a run that is
  killed leaves behind is then in the work directory, and it is removed
  with it when the job is finished.
- A file can be renamed only within one file system. If the work directory
  is on another file system than the pack, the temporary file is written
  next to the pack, as `<PACK>.<number>.tmp` and
  `<PACK>.report.json.<number>.tmp`. `merge` has no work directory and
  writes its temporary files in this way too.
- A temporary file with the number of the running process is a leftover of
  an earlier process with that number, and the run replaces it. Next to
  the pack, a file with another number may belong to a run that is alive,
  and it is never touched. Inside the work directory the run holds the
  lock, so no other run is alive there: when the job is finished, the
  temporary files of every number are removed with the directory.
- An error of writing names the path that could not be written: the
  temporary file, or the file that it was to be renamed to. The work
  directory must be writable to finish a job, also if every flop is solved,
  because the pack is written there first.

A run that is killed leaves what it had written at that moment:

- A temporary file: in the work directory, or next to the pack in the two
  cases above and during the check of the path. Such a file is never read.
  It is safe to delete when no run uses the pack or the work directory.
- The work directory with the flops that were solved. `resume` goes on
  from it.
- With `--overwrite`, the new pack next to the report of the pack that it
  replaced, if the run is killed between the two files. `verify` then
  fails, because the report states another job or another date.
  `reisko resume <WORK> --overwrite` writes both again from the parts,
  without a solve.
- The pack without a report, if no report was there before. `resume` with
  `--overwrite` writes both again in the same way.
- The complete pack and its report next to the work directory, or to what
  is left of it, if the run is killed while it removes the directory.
  `resume` then finishes without a solve, as long as the directory still
  has its `job.json`. If only the file `lock` is left, `resume` cannot tell
  which job the directory was for, and says how to check the pack: see
  [the work directory](#the-work-directory).
- A work directory with nothing but an empty file `lock`, if the run is
  killed while it creates the directory. `generate` takes it like an empty
  directory.

The result is written to standard output when the pack is in place and the
work directory is removed. If it cannot be written, for example because a
limit on the size of a file is reached, the exit status is 1, and the pack
and its report are complete all the same.

Then:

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
- **The values at the start of the turn.** If the job asks for them, one
  more block for every line of the flop that leads to the turn: see
  [the values at the start of the turn](#the-values-at-the-start-of-the-turn).
  They are computed from the solve of the flop when it ends, with a best
  response for every turn card and each player. `resume`, `split` and
  `merge` follow the job in the same way: a part holds the values if the
  job asks for them, and a part without them is not a part of such a job.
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
wrote packs/tiny.pack with 87329 bytes and packs/tiny.pack.report.json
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
- `lock`: a file with the one line `reisko work directory`. A run holds a
  lock on it for as long as it uses the directory.

Every file is written under a temporary name and renamed when it is
complete. A work directory can be copied to another machine, with all of
its files.

The file `lock` is the mark of a work directory. A directory is taken as
one only if it has a regular file `lock` with exactly that line. The run
that creates a work directory writes the file, and it does so only in a
directory that it just made or that is empty. A run writes nothing into a
directory that it refuses, and it removes files only from a directory with
the mark.

A run reads `lock`, `state.json`, `job.json` and the parts only if they are
regular files. A link, a pipe or any other kind of file of such a name is
not read. For `lock`, `state.json` and `job.json` the directory is then
refused. A part of another kind counts as damaged, and its flop is solved
again. The same holds for a part that is larger than a part of the job can
be: eight bytes for every action of every decision of the flop and each of
the 1,176 hands, and one mebibyte more. Such a part is not read to its end.
A directory with the name of a part is the one exception: a part cannot
take its place, so the run stops before it solves anything, with one line
that names the directory.

The kind of a file is looked at before the file is opened, and checked
again on the file that was opened. Nothing is written through a link. The
two looks are not one step: someone who can change the work directory while
a run starts can put a pipe at a name in the moment between them. The run
then waits for a writer of the pipe and holds the lock for as long.

The mark is checked when a run starts. The run then holds the lock file
open. Before every file that it writes into the directory, and before every
file that it removes, it checks that the file it holds is still the file
`lock` of the directory: before `job.json`, before `state.json`, before
each part, before the pack and, on its own, before the report, which are
both written inside the directory first. If the directory was moved away,
removed or exchanged for another one in the meantime, the run stops with
the exit status 1 and one line that says so, and it writes and removes
nothing at the path. This check and the write after it are two steps too,
so an exchange in the moment between them is not seen. The check knows the
lock file by its number in the file system: a directory whose `lock` is a
hard link to the lock file of the run passes it. On a system other than
Unix the check sees only whether a regular file `lock` is there.

One run uses a work directory at a time. A second `generate` or `resume`
on the same directory ends with the exit status 1. Its message depends on
the moment:

- "the work directory is in use by another run", if the first run goes on.
  A run that only looks at a directory holds the lock for a moment, so a
  lock that is held is tried again for about a quarter of a second first.
- "another run removed the work directory while this run waited for it",
  if the first run finishes within that quarter of a second.
- "exists already; give --overwrite to replace it", if the first run has
  finished and its pack is there.
- "this job was started before", for a `generate`, if the first run has
  ended and left the work directory. If the first run was for another job,
  the message is "the directory holds another job" with the name of that
  job.

The same holds for two runs that start on a directory with nothing but an
empty file `lock`: one of them takes the directory, and the other gets one
of these messages. A work directory that is a link to nothing is not in
use by anyone: it is refused as a path that is not a work directory.

The operating system drops the lock when a process ends, so a run that was
killed leaves no lock behind. The file `lock` stays, and by itself it locks
nothing.

Some file systems have no locks. On such a file system a run writes one
warning to standard error and goes on without a lock. Then it is for the
user to see that only one run uses the work directory.

`generate` does not touch a directory that exists. If it is the work
directory of the same job, the message says to go on with `reisko resume`
and gives the command. If it holds another job, the message names that job.
There are three exceptions:

- A directory that is empty is used as if it were new.
- A directory with nothing but an empty regular file `lock` is that of a
  run that was killed between creating the file and writing the mark. It is
  taken like an empty directory, and the mark is written into the file.
- A directory with the mark and without `state.json` is that of a run that
  was killed right after its start, or while it removed the directory. It
  holds no solved flop, and `generate` starts the job over in it. Such a
  directory holds the file `lock` and nothing else but `job.json` and
  temporary files of `job.json` and `state.json`.

Every other directory is refused, and nothing in it is touched: a
directory without the mark, also if it holds a file `job.json`, and a
directory with the mark and a file that is none of the above.

`resume` looks at the path of the pack before it solves anything. If the
pack and the report of the job are complete there, the job is finished:
`resume` solves nothing, writes nothing, removes the work directory and
ends with the exit status 0 and the usual result. This is what a run leaves
that was killed while it removed its work directory, and what a run with
`--keep-work` leaves. It holds with `--overwrite` too, and also for a
directory that has lost its `state.json` on the way and still has its
`job.json`. With `--strict`, a pack in place that holds a flop above the
target is an error that says so, and the directory is kept. The pack counts
as the output of the job if it is a valid pack
that states the job, the version of the tool and every flop with all of its
blocks, with the date and the name of the job file of `state.json` if that
file is there, and if the report next to it agrees with it. The pack is
read once for this.

Without `state.json` and without the complete pack of the job, `resume`
cannot go on. For a directory that `generate` starts over in, it says to
start the job again with `generate`. `generate` does not look for a pack
that is in place: with `--overwrite` it solves every flop again.

A directory with nothing but its file `lock` does not say which job it was
for. A run that is stopped at the very end of the removal leaves it next to
its complete pack, and so does a run that is stopped right after it created
the directory. If something is at the path of the pack, `resume` does not
guess: it ends with the exit status 1 and says that the pack may be
complete, to check it with `reisko verify`, and to remove the directory if
it is. It removes nothing. `generate` says that the pack exists already.

When a job is finished, the run removes its files from the work directory
and then the directory. This holds only for a directory with the mark. The
files of a job are those with these names:

- `job.json`, `state.json` and `lock`.
- `<flop>.part` for the flops of the job.
- The temporary files of `job.json`, `state.json` and these parts:
  `<name>.<number>.tmp`, and `<name>.tmp` as an earlier version wrote it.
- `output.<number>.tmp`, the temporary file of the pack and its report.

The parts and the temporary files are removed first, then `state.json`,
then `job.json`, and `lock` last, while the run still holds the lock. A run
that is killed on the way leaves the complete pack and its report, and a
directory that `resume` finishes without a solve while `job.json` is still
there. With only `lock` left, `resume` says how to check the pack and that
the directory can be removed, as described above.

An entry that no run wrote stays, and so does the directory. The same
holds if a file of the job cannot be removed: the removal stops there. The
pack is in place by then, so the run succeeds with the exit status 0. It
writes a warning to standard error that names the entry in the way, and
the field `work` of the result names the directory that is left. A
directory that is empty and still cannot be removed stays too, and the
warning then gives the error of the system. That is so for the current
directory, as with `--work .`, and for a work directory that is a link to
a directory.

### The report

The report `<PACK>.report.json` says what the solve of every flop reached:

```json
{
  "schema": 1,
  "kind": "report",
  "job": "tiny",
  "generated": "2026-12-23",
  "solver_version": "0.1.0+results.3",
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
| `<WORK>` | required | The work directory of the job. A separator at the end of the path is ignored. |
| `--out <PACK>` | `<WORK>` without `.work` | The path of the pack to write. Needed if the name of the work directory does not end with `.work`. |
| `--threads`, `--max-flops`, `--strict`, `--overwrite`, `--keep-work`, `--pretty` | | As for `generate`. |

The job, the date and the name of the job file are read from the work
directory, so the job file is not needed again. Every part is checked in
full. A part is reported and solved again if it is damaged, if it is not a
regular file or too large for a part of the job, if it belongs to another
flop or to another job, if it states another version of the solver or
another date than the work directory, or if it holds a block in an encoding
that this version does not read. A flop that was being solved when a run
stopped starts again.

A message that says to go on with `resume` gives the whole command. It
holds `--out <PACK>` if the name of the work directory does not end with
`.work`, as after `generate --work mywork`, because `resume` cannot tell
the path of the pack from such a name. The paths in the command are shown
as they are. A path with a space, or with another character that a shell
reads in its own way, has to be quoted when the command is typed.

The name of the job file in `state.json` goes into the manifest of the
pack. A state file whose name is not the name of a file, by the rule for
the job file of `generate`, is refused.

A job is finished by the same version of the solver that started it. A
work directory of another version is refused, because its parts were solved
to other numbers.

The version of the solver is the version of the tool and, behind it, the
revision of the results of the postflop solver, such as `0.1.0+results.1`.
The revision is raised by every change of the solver that alters what a
solve gives: a strategy, a value, an exploitability or the iteration at
which a solve ends. Such a change can come between two releases of the tool,
so the version of the tool alone does not tell two solvers apart. A work
directory or a pack that states the version of the tool alone was written
before the revision was part of it, and counts as another version.

## `reisko split` and `reisko merge`

`split` divides a job into parts that run on their own, for example on
several machines. `merge` puts the packs of the parts together.

```sh
# Four parts of a job.
reisko split jobs/button.json --parts 4 --out-dir jobs/parts

# Each part runs like every job, anywhere, with the same date.
reisko generate jobs/parts/button.part-1-of-4.json --out parts/1.pack --date 2026-12-23

# The packs of all parts, with the job that was split.
reisko merge jobs/button.json parts/1.pack parts/2.pack parts/3.pack parts/4.pack \
    --out packs/button.pack
```

| Argument of `split` | Default | Meaning |
|---|---|---|
| `<JOB>` | required | The job file. |
| `--parts <COUNT>` | required | The number of parts, at most the number of flops of the job. |
| `--out-dir <DIR>` | required | The directory for the job files of the parts. It is created if it does not exist. |
| `--overwrite` | off | Replace job files of parts that exist. Anything at the path of a part counts, also a link that leads nowhere. |
| `--pretty` | off | Indent the JSON. |

A part is a job file: the job with every default filled in and some of its
flops, and nothing else changed. Its file has the name of the job file with
the number of the part, such as `button.part-1-of-4.json`. The name of the
job file and the names of its parts follow the rule for the job file of
`generate`. `split` checks them before it writes anything or creates the
directory of the parts, so a part that it writes is never refused for its
name. The limit of 230 bytes leaves room for the temporary name under which
a part is written, on a file system whose names have at most 255 bytes. The
name of a part is the name of the job file without its extension, then
`.part-<number>-of-<count>.json`, with the number written in as many digits
as the count. For a job file that ends with `.json` and up to 9 parts, the
name of a part is 12 bytes longer than that of the job file: a job file
with a name of 218 bytes can be split, and one of 219 bytes cannot. With 10
to 99 parts it is 14 bytes longer.

The parts are written one after another. If writing fails on the way, the
parts that were written before stay. The same command with `--overwrite`
writes all of them again.

The flops are
dealt out in turn, in the order of the job: the first flop to the first
part, the second to the second, and so on. With all flops of a job, every
part gets flops of every type, so the parts take about the same time.

A part is generated, resumed, estimated and verified like every job.

| Argument of `merge` | Default | Meaning |
|---|---|---|
| `<JOB>` | required | The job file that was split. Its name follows the rule for the job file of `generate`. |
| `<PACK>...` | required | The packs of the parts, in any order. |
| `--out <PACK>` | required | The path of the pack to write. |
| `--date <DATE>` | the date of the parts | The date of the generation that the manifest records. |
| `--overwrite` | off | Replace the pack and its report if they exist. |
| `--pretty` | off | Indent the JSON. |

`merge` checks every pack in full, as `verify` checks its structure, and
then:

- **The same job.** The job in the manifest of every pack is the job that
  was given, apart from its flops, and its flops are flops of the job. A
  pack of another job is refused with the field that differs.
- **Complete parts.** Every pack holds all flops of its own job, with all
  blocks. No block is in an encoding that this version does not read.
- **Its own flops only.** The manifest of a pack states the exploitability
  of the flops that the pack holds, and of no other flop.
- **No overlap.** A flop is in one pack only. A part that is given twice is
  refused with the flop and the two packs.
- **Nothing missing.** Every flop of the job is in a pack. A missing part
  is refused with the flops that are in no part.
- **One solver.** All packs state the same version of the solver.
- **One date.** All packs state the same date, or `--date` gives the date
  of the pack.

The pack is then written from the blocks of the parts, with the job that
was given as its settings. It is the same, byte for byte, as the pack of one
run of `generate` on the job file with the same date. The manifest records
the name of the job file that was given to `merge`. Nothing is written if a
check fails. The path of the pack is checked as `generate` checks it, and
the pack and its report are written in the same way. With `--overwrite`,
the pack is written first, and a report that exists is then replaced. It is
removed if the parts have no reports and no new report is written.

If every pack has its report next to it, the reports are put together to
the report of the pack, which is then also the same as that of one run.
Otherwise no report is written, and the result says so.

A report is checked against its pack before anything is written, as
`verify` checks it: the job, the date, the version of the solver, the
flops, and the exploitability of every flop. A report that does not agree
with its pack is refused. The number of iterations is only in the report,
so `merge` cannot check it. `verify` checks it when it solves a flop again.

## `reisko iterate`

`iterate` solves preflop and the flops of its lines in turn. The value of a
line that reaches the flop depends on the ranges that the preflop strategy
brings to it, and the preflop strategy depends on these values. The command
solves the two in rounds, hands out the mean of the preflop strategies of
all rounds, and states in every round what a best response gains against
that mean strategy. It works on a preflop tree of two players.

The loop is a damped search for a fixed point. It has no proof of
convergence, and in the cases that were measured the exploitability of the
mean strategy does not fall to a small number: see
[What was measured](#what-was-measured).

```sh
# Start an iteration, or go on with one.
reisko iterate docs/jobs/iteration.json --work iteration

# The mean strategy of the last round, as `solve preflop --json` writes it.
ls iteration/round-*.mean.json
```

| Argument | Default | Meaning |
|---|---|---|
| `<ITERATION>` | required | The iteration file. |
| `--work <DIR>` | required | The directory of the iteration. It is created if it does not exist. |
| `--date <DATE>` | today in UTC | The date of the generation that the packs record, as `YYYY-MM-DD`. The date of the first start is kept. A later start gives none or the same one. |
| `--threads <COUNT>` | all cores | The number of threads that work on a flop, 1 to 1024. The result does not depend on it. |
| `--max-flops <COUNT>` | no limit | Solve at most this number of flops in this run. The run then stops, and the same command goes on. |
| `--jobs-only` | off | Write the job files of the round that is due and solve no flop. See [Several machines](#several-machines). |
| `--json`, `--pretty` | off | Write the result as JSON on one line, or indented. The default is text. |

### The rounds

1. The first round solves preflop with the equity model at every line that
   reaches the flop, as `solve preflop` does.
2. The mean of the preflop strategies of all rounds so far is taken. For
   every line that is solved, a job is made: its ranges are the ranges that
   this mean strategy brings to the flop of the line, its pot and stack are
   those of the line, and the rest comes from the template of the iteration
   file. The job is generated into a pack like every job.
3. The next round solves preflop again. A line with a pack gets the value
   of every hand class from its pack, and every other line the model.
4. The rounds stop when the mean strategy is exploitable by at most the
   target, when the sampling error hides the rest, at the round limit, or
   after the first round if no line is solved.

**The result is the mean strategy.** It is the mean of the preflop
strategies of all rounds, taken as regret minimization takes the mean of
its strategies: at every decision, the frequency of an action for a hand
class is the mean over the rounds, each round weighted with how often its
strategy brings the class to the decision. The ranges of this strategy at
every flop are then the mean of the ranges of the rounds. So the strategy
that is handed out and the ranges that the jobs are solved for are the same
thing, up to three things that the jobs do to a range: the rounding of a
weight to four decimals, the smallest weight of 0.0001 for every class, and
`min_weight`.

A preflop solve takes the values of its flops as fixed. A hand class that
is worth nearly the same with two actions then moves from one to the other
with a small change of its values, and the solutions of single rounds keep
swinging. That is why the result is the mean and not the last solution.

**The exploitability.** Every round evaluates the mean strategy within the
values of the round, the packs of the round before and the model: what each
seat gains with an exact best response before the flop, in big blinds, and
the mean of the two gains. This is the measure of the iteration. It takes
the values of the flops as given, so it does not include what the solutions
of the flops leave open: the reports of the packs state that for every
flop. In the first round the mean strategy is the solution of the round,
and the number is that of a solve within the model.

**The remaining change.** The packs of a round were solved for the mean
strategy of the round before. `change` states how far the ranges of the
mean strategy moved since then, as the mean difference of how often a hand
class takes a line to the flop, over the lines, the seats and the 1,326
hands, and as the largest difference. In round `k` it is one `k`-th of
`distance`, which is how far the ranges of the preflop solution of the
round are from the ranges that its flops were solved for. The change falls
with the rounds by construction and is not a sign of an equilibrium. The
result states the change of the last round as `remaining_change`: the
exploitability of the result was measured within values that belong to
ranges this far from its own.

**The stop.** `target` is the exploitability in big blinds at which the
rounds stop, with the reason `target`. The first round cannot stop the
rounds this way, because it has no packs. The default of 0.01 big blinds is
ten times the default target of a preflop solve, and of the size of what a
flop that is solved to 0.3 percent of a pot of 3 to 5 big blinds leaves
open. The other reasons are `sampling_error`, `round_limit` and `no_lines`.
No reason claims that the loop converged. A first round after which no
line is solved stops with `no_lines`, also with a round limit of 1. With a
round limit of 1 and a line to solve, the reason is `round_limit`, and the
text says that the one round is within the model and is not compared with
the target.

### The ranges of a job

The weight of a hand class in the range of a job is its share of the
largest weight of the range, rounded to the four decimals of range
notation. Every class gets the smallest weight, 0.0001, at least. So the
pack of a line holds a value for all 169 classes of both players, also for
a class that the seat never plays on the line: that value says what taking
the line with the class would be worth.

This makes a flop as expensive as a flop with all hands of both players.
`min_weight` leaves out the classes below a share of the largest weight. A
class that is left out is valued by the model on that line, and the line is
labeled `partly_solved`. The values of the model and of the pack differ, so
a range can then move toward the classes that the model values. A class
that the job of the round before held stays in the range with the smallest
weight.

### Solved and modeled lines

Every round labels every line that reaches the flop:

| Label | Meaning |
|---|---|
| `solved` | The line has a pack, and the pack has a value for every hand class that the ranges of the line hold. |
| `partly_solved` | The line has a pack, and a class of the ranges has no value in it. The model values that class. The preflop solution counts the line as modeled. |
| `modeled` | The model values the line. The reason is stated. |

| Reason | Meaning |
|---|---|
| `first_round` | The first round has no packs. |
| `not_listed` | The iteration file lists the lines to solve, and this one is not among them. |
| `same_pot_and_stack` | Another line of the tree reaches the flop with the same pot and stack. The preflop solver asks for values by pot and stack, so the two could not be told apart. |
| `reach_below_minimum` | Both seats take the line in a smaller share of the deals than `min_reach`. |
| `no_hands` | With `min_weight`, a range of the job would be empty. |
| `no_flops` | The ranges cannot be dealt on any flop of the iteration. |

A line that was solved in a round stays solved in the rounds after it. A
line that ends with an all-in and a call does not reach the flop. The
preflop solver values it exactly.

A pack is used for a line only at the pot and the stack of that line, in
whole chips. Its values are not scaled to another pot.

### The flops and the sampling error

`flops` is `"all"`, a list of flops, or a sample such as
`{ "sample": 60, "seed": 1 }`. A sample draws that number of the 1,755
strategically distinct flops with the seed, each flop with the same chance
and none twice. Every round and every line uses the same flops. A flop that
the ranges of a job cannot be dealt on is left out of that job.

In the value of a hand class, a flop counts with the number of actual flops
that it stands for, of 22,100. With a sample the value has a sampling
error. The result states it for every line with a pack, in big blinds: the
largest standard error of a class and the mean over the classes, each class
with its share of the deals. The error is that of a ratio of two sums over
a sample without replacement. It says how far the values are from those of
all 1,755 flops for the strategies of the pack, and nothing about the
strategies themselves. For a list no error is stated, because a list is
not a sample.

The error is an estimate from the same flops as the value, and it has
limits that the result states:

- An error of 0 is stated only for all flops. A hand class for which the
  sample shows no spread has a value and no error: it has hands on fewer
  than two flops of the sample, or its flops leave no spread around its
  value, as with the same value on each of them. A flop shows a spread if
  it is further from the value than 2^-40 of its size, about 9.1e-13,
  which is above what the rounding of the sums can make. The line counts
  and names these classes.
- A sample of one flop has no error at all, and the line says that none can
  be stated.
- With few flops the stated error is too small. In a test with samples from
  a set of 45 solved flops, the share of the class values within one, two
  and three stated errors of the value of all 45 flops was:

| Flops of the sample | Within 1 error | Within 2 errors | Within 3 errors |
|---|---|---|---|
| 25 | 63 percent | 93 percent | 99 percent |
| 10 | 66 percent | 90 percent | 96 percent |
| 5 | 60 percent | 82 percent | 92 percent |
| 2 | 38 percent | 55 percent | 63 percent |
| a normal error | 68 percent | 95 percent | 99.7 percent |

A sample of fewer than 10 flops is marked as small: the line states its
error with a warning that the error is too small.

With a sample, the exploitability is measured within values that have a
sampling error, so a target below what the sample can tell apart would
claim more than the sample knows. From the second round on, the command
evaluates the mean strategy a second time with every class value moved by
its standard error, up or down by a seeded coin, and states how far that
moves the exploitability, as `sampling`. If the exploitability is above the
target by no more than this, the rounds stop with `sampling_error`: more
rounds do not help, and more flops do. This is one draw and not a bound.
The move is stated, and can stop the rounds, only if every pack of the
round has at least 10 flops and an error for every class. Otherwise
`sampling` is `null`, and the sampling error stops nothing.

### The directory

| File | Content |
|---|---|
| `lock` | The lock file with the mark of a work directory. |
| `iteration.json` | The iteration with every default filled in. |
| `state.json` | The name of the iteration file, the date of the first start and the version of the solver. |
| `round-NNN.json` | What the round found: the numbers of the result, the ranges of the mean strategy at every node of the preflop tree, and the ranges of the jobs. It states the CRC-32 of each of the two solutions of the round and, as its last field `checksum`, the CRC-32 of every byte of the file before that field. |
| `round-NNN.mean.json` | The mean of the preflop strategies of the rounds up to this one, in the form that `reisko solve preflop --json` writes. It is evaluated and not solved: its `report.solver` is `evaluated`, it states no iterations, and its values and gains are those within the values of the round. |
| `round-NNN.preflop.json` | The preflop solution of the round itself, as `reisko solve preflop --json` writes it. In both solutions, `settings.max_nodes` is the number of nodes of the preflop tree and not `preflop.max_nodes`, so the solutions do not depend on that limit. |
| `round-NNN.line-K.json` | The job of the line that ends at the node `K` of the preflop tree, for the ranges of the round. |
| `round-NNN.line-K.pack` | The pack of that job, with its report next to it. |

The directory is protected like the [work directory](#the-work-directory)
of `generate`. A run holds the lock for as long as it lives, so two runs do
not share a directory. A run writes only into a directory that is new or
empty or has the mark, checks before every write that the directory is
still the one that it locked, and writes every file under a temporary name
first. The packs are written by the code of `generate`, with a work
directory `round-NNN.line-K.pack.work`.

**What is removed.** Three things, and nothing else:

- The work directory of a pack, by the code of `generate`, when the pack
  and its report are written. Next to a pack that is in place, the rest of
  a work directory that a killed run left goes too: a directory with
  nothing but its lock file with the mark, and an empty directory. An
  empty directory at that path is removed whoever made it.
- The temporary files of a run that was killed. When a run starts and
  holds the lock, it removes every regular file of the directory whose
  name is that of a file of the table above, or of a report of a pack,
  followed by the number of a process and `.tmp`. A link, a pipe or a
  directory of such a name stays at that point.
- Whatever has the temporary name of a file that the run writes, at the
  moment of the write: the name of the file, the number of the process of
  this run and `.tmp`. A file, a link or a pipe of that name is removed,
  and a link is not followed. A directory of that name stays, and the
  write fails.

The packs, the jobs and the files of every round stay, and a user removes
the packs that are not needed any more.

A temporary file counts as that of a dead run because the run holds the
lock of the directory. That covers the runs of `iterate` and not a command
that writes into the directory without the lock. `reisko merge --out` to
the path of a pack writes the pack under such a temporary name first. A
run of `iterate` that starts in that moment removes the file, and the
merge then fails with an error and writes no pack. So put a pack into the
directory while no run of `iterate` starts on it.

**What is not touched.** A path of the directory is never trusted:

- A file at the path of a pack is used only if it is the complete pack of
  the job of its line and round. Any other file there stops the run. A
  pack that is in place is never solved again and never replaced.
- A directory at the path of the work directory of a pack is used only if
  it is a work directory of that job: its `job.json` is that job, with a
  state or without one. A work directory of another job, another kind of
  directory or a file there stops the run. A directory with the mark,
  without a state and without a `job.json` holds no job. The job of the
  line is started in it if the pack is not in place.
- A work directory of the job next to a pack that is in place is finished
  only if the pack came from it: see below. Otherwise the run stops, and
  the pack and the directory stay as they are.
- A file at the path of the report of a pack that is not there stops the
  run.

The message names the path and says that the command neither uses nor
removes it. A directory that does not have the mark, or that has the mark
and no state and holds other files, is refused as a whole. In a directory
with a started iteration, an entry that is not one of the files above is
not read, replaced or removed.

Two kinds of files are written again without a look at what is there: the
job of a line whose pack is not in place, and the two solutions of a round
that is being solved. They are written by renaming a temporary file, so a
link of that name is replaced and not followed.

**Stopping and going on.** The same command on the same directory goes on.
A round that is finished is read from its file. A pack whose generation
was stopped is resumed from its work directory. A run that was killed at
any point and one that ran through end with the same files, byte for byte,
with the same date.

A pack that is in place is taken as it is, wherever it came from. No flop
of it is solved, and it is not written again. A pack that was merged from
parts needs no report. A work directory next to the pack is finished only
if it is what a run of this pack left that was killed at its end:

- The pack has no report, the directory holds every flop of the job, and
  its parts give the bytes of the pack. The report is written, and the
  directory is removed.
- The pack has its report, and the two are what the directory wrote: the
  report agrees with the pack, and the pack states the job in the
  directory. If the directory still has its state, the pack also states
  the date and the name of the job file of that state. The directory is
  removed, also if parts of it are gone already.

Any other work directory of the job next to the pack stops the run: one
with some of the flops next to a pack that was merged elsewhere, or one of
another date. The pack and the directory stay as they are. The message
says so and names the two ways to go on: remove the directory to go on
with the pack, or move the pack away to solve the flops from the
directory.

A run that is finished answers from its round files without solving. It
answers only if the files that it names are there: the two solutions of
every round must be the files that the round wrote, and the packs of the
last round must be the packs of their jobs. Otherwise the error names the
file.

A round file is read only if it is what its round wrote, byte for byte:
its bytes must have the checksum that its last field states. One changed
digit, a changed reason of a stop or an added space is refused, in a run
that goes on as in one that answers. A file that does not read as the
round file is refused in the same way: a file without the field
`checksum`, as a build before the checksum wrote it, a file that is cut
short, and the file of another round or iteration. Every such error names
the file and what is wrong with it, and it ends with the same two
statements: the command does not replace the file, and it solves the round
again after the file is moved away. The round then gets the same file as
in a run without the damage. The checksum finds damage and edits that
leave it as it is. It does not protect against an edit that also writes a
new checksum.

**Memory.** Before anything is solved, the command checks the memory of
the stored values of the largest job that a round can ask for: the job of
every line that can be solved, with every hand class in both ranges,
against `postflop.solve.memory_limit`. The ranges of a line grow from round to
round at most to that, so a run that passes does not fail on memory in a
later round. Without a started iteration at the path of the directory,
the check runs before a directory is created. A directory with a started
iteration is opened and its round files are read first, and the check runs
before the first round that is not there. A run that is finished solves
nothing, so it answers with any memory limit.

Opening a directory with a started iteration does two things before the
check: `iteration.json` takes the limits of the iteration file, and the
temporary files of a run that was killed are removed. So both happen in a
run that then fails the check, with the exit status 1, and in a run on a
finished directory with a limit that no job fits, which answers with the
exit status 0. No file of a round changes in either.

**What may change between two runs.** The directory holds one iteration.
Two settings of the iteration file may change between two runs on one
directory, because they change no result: `postflop.solve.memory_limit`
and `preflop.max_nodes`. The directory then takes the new file, also when
the run then fails the check of the memory. The job of a line whose pack
is not in place is written again, so it states the new memory limit. A
pack states the limit with which its generation started. A pack that is
started after the change states the new limit. A pack whose generation
was stopped before the change goes on from its work directory, which
holds the job of its start: it states the old limit, next to a job file
with the new one. The command takes such a pack, because the memory limit
is no part of what it compares. A directory with such a change can differ
in these jobs and packs and in `iteration.json` from one of a run without
it, and in no round file and no solution. The limit of the nodes is stated
in `iteration.json` only. The number
of threads is an argument and may change too. Any other change is refused
as another iteration: also the round limit, the target and the texts,
which the packs state. The same version of the tool that started an
iteration finishes it.

### Several machines

The preflop solves and the bookkeeping run on one machine. The flops of a
round can be solved anywhere, because a round is a set of ordinary jobs:

```sh
# Write the job files of the round that is due.
reisko iterate docs/jobs/iteration.json --work spread --jobs-only

# Split a job, generate the parts anywhere, and merge them to the path of
# the pack of the line.
reisko split spread/round-001.line-4.json --parts 2 --out-dir parts
reisko generate parts/round-001.line-4.part-1-of-2.json --out parts/1.pack
reisko generate parts/round-001.line-4.part-2-of-2.json --out parts/2.pack
reisko merge spread/round-001.line-4.json parts/1.pack parts/2.pack \
    --out spread/round-001.line-4.pack

# Go on: the pack is taken, and the next round is solved.
reisko iterate docs/jobs/iteration.json --work spread
```

The command takes any file at the path of a pack that is the complete pack
of the job of the line, from this version of the solver. It reads the pack
in full and checks it as `verify` checks its structure. It does not compare
the date. Run `merge` while no run of `iterate` uses the directory.

### Iteration files

An iteration file is a JSON object. This one is
[docs/jobs/iteration.json](jobs/iteration.json), which the examples of this
section use:

```json
{
  "schema": 1,
  "name": "example",
  "description": "A small iteration to try the command on: 10 big blinds, the pot after a raise and a call, two flops, a small tree and two iterations for a flop. Two rounds solve one pack with every hand class of both players.",
  "preflop": { "stacks": [1000, 1000], "target": 0.0001 },
  "postflop": {
    "tree": {
      "max_raises": 0,
      "sizes": {
        "flop": {
          "out_of_position": { "bets": [0.5], "raises": [] },
          "in_position": { "bets": [0.5], "raises": [] }
        },
        "turn": {
          "out_of_position": { "bets": [], "raises": [] },
          "in_position": { "bets": [], "raises": [] }
        },
        "river": {
          "out_of_position": { "bets": [], "raises": [] },
          "in_position": { "bets": [], "raises": [] }
        }
      }
    },
    "solve": { "target": 0.05, "max_iterations": 2 }
  },
  "flops": ["Ks 7d 4c", "8h 8d 3c"],
  "lines": ["raise:250,call"],
  "rounds": 2,
  "target": 0.01,
  "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
}
```

| Field | Default | Meaning |
|---|---|---|
| `schema` | required | The version of the format: `1`. |
| `name` | required | 1 to 40 letters, digits, hyphens, underscores and periods, not starting with a period. The jobs are named after it, with the round and the node of the line. |
| `description` | empty | A free text of up to 1,000 characters. |
| `preflop.stacks` | required | The stacks of the small blind and of the big blind in chips, before the blinds are posted. |
| `preflop.small_blind`, `preflop.big_blind`, `preflop.ante` | `50`, `100`, `0` | The blinds and the ante in chips. |
| `preflop.limp`, `preflop.all_in` | `false`, `true` | As `--limp` and the opposite of `--no-all-in` of `solve preflop`. |
| `preflop.open_sizes`, `preflop.three_bet_sizes`, `preflop.four_bet_sizes` | `[2.5]`, `[3.0]`, `[2.3]` | The raise sizes as multiples of the bet that is raised: up to 16 numbers above 1 and of at most 1000 each. |
| `preflop.per_caller` | `1.0` | What a raise grows by per caller, in bets, 0 to 1000. |
| `preflop.max_nodes` | `10000` | The largest number of nodes of the preflop tree, 1 to 100000. |
| `preflop.target` | `0.001` | The target of a preflop solve in big blinds, 0 to 1000. |
| `preflop.max_iterations` | `5000` | The largest number of iterations of a preflop solve, 1 to 10000000. |
| `model.position_edge`, `model.rake`, `model.rake_cap` | `0`, `0`, none | The settings of the model, as `--position-edge`, `--rake` and `--rake-cap` of `solve preflop`. The model does not read the rake of the template. |
| `postflop.rake`, `postflop.tree`, `postflop.solve`, `postflop.pack` | the defaults of a job | The template of the jobs: these fields of a [job file](#job-files), as they are written there. The iteration reads the values at the start of the flop only, so it does not need `pack.turn_values`, which is off by default. |
| `flops` | required | `"all"`, a list of flops as in a job file, or `{ "sample": <1 to 1755>, "seed": <number> }` with a seed of 0 by default. |
| `lines` | `"all"` | The lines to solve: `"all"`, or a list of up to 16 lines as `solve preflop --line` writes them, such as `"raise:250,call"`. |
| `min_reach` | `0` | A line is solved only if both seats take it in at least this share of the deals, 0 to 1. |
| `min_weight` | `0` | A hand class below this share of the largest weight of its range is left out of a job, 0 to 1. |
| `rounds` | `10` | The round limit, 1 to 999: the largest number of preflop solves. |
| `target` | `0.01` | The rounds stop when the mean strategy is exploitable by at most this, in big blinds, 0 to 1000. |
| `data.license`, `data.generated_by` | required | The license and the origin that the packs state, as in a job file. |

An unknown field is an error, also in the template. Every number has
bounds, and the template is checked by the reader of job files with the pot
and the stack of every line that can be solved. A message keeps at most 200
characters of a rejected input. A file of more than 1 MiB is not read.

The same iteration file gives the same result on every machine, with every
number of threads and in any number of runs.

### Cost

A round solves every flop of the iteration for every solved line. With the
default `min_weight` a flop is solved with all 1,326 hands of both players.
In one measurement, such a flop with one bet size on the flop and none
after it took 90 to 120 seconds for 30 iterations, on an Intel N95 with
four threads while the machine ran other work, at a load average above 9.
An iteration over all 1,755 flops is a matter of the hardware at hand. A
sample of the flops, a list of the lines that matter, and `min_reach` keep
a round small.

The size of the preflop tree counts too. A round keeps 338 numbers for
every node of the tree in its round file, and writes two solutions of a
similar size. Each of these files is read with a limit that follows from
the tree: one mebibyte, 10,816 bytes for a node and 150,000 bytes for a
line that reaches the flop. A file that a run writes is within the limit
of the run that reads it. A tree with 16 sizes at each of its three levels
has 26,213 nodes and 4,368 lines that reach the flop: its limit is 940 MB
for each file, every round solves and evaluates a preflop tree of that
size, and every solved line is one job over all flops in every round. No
such iteration was run.

### What was measured

Two cases were measured. Both have ten big blinds, the pot after a raise
and a call as the one line that is solved, a tree with one bet size on the
flop and none after it, and a list of flops, so no sampling error is
stated. The exploitability is that of the mean strategy within the values
of its round, in big blinds. Round 1 is a solve within the model.

The first case has every hand class of both players in the ranges of the
jobs, three flops and at most 20 iterations per flop. It is the ignored
test `the_mean_strategy_with_every_class_in_the_ranges_is_measured`. Its
six rounds took 472 seconds in release on an Intel N95 with four threads,
while the machine ran other work at a load average of 6 to 17.

| Round | Exploitability | Gain of the small blind | Gain of the big blind | Mean change | Mean distance |
|---|---|---|---|---|---|
| 1 | 0.00010 | 0.00006 | 0.00013 | | |
| 2 | 0.13912 | 0.11852 | 0.15973 | 0.18499 | 0.36997 |
| 3 | 0.08881 | 0.10607 | 0.07155 | 0.07001 | 0.21004 |
| 4 | 0.05944 | 0.07430 | 0.04459 | 0.03607 | 0.14430 |
| 5 | 0.04510 | 0.05252 | 0.03769 | 0.02297 | 0.11484 |
| 6 | 0.03616 | 0.03984 | 0.03248 | 0.01596 | 0.09578 |

The exploitability falls in every round from the second on, by a factor of
3.8 over four rounds. That is a little faster than one over the number of
rounds. After six rounds it is 3.6 times the default target. The rounds
stop at their limit.

The second case is the small case of the tests: one flop, at most 8
iterations per flop, and `min_weight` 0.5, so that 9 to 81 percent of a
range of its line is valued by the model, depending on the seat and the
round. A run of six rounds:

| Round | Exploitability | Gain of the small blind | Gain of the big blind | Mean change | Mean distance |
|---|---|---|---|---|---|
| 1 | 0.00010 | 0.00006 | 0.00013 | | |
| 2 | 0.01454 | 0.00163 | 0.02746 | 0.07724 | 0.15448 |
| 3 | 0.02508 | 0.01016 | 0.03999 | 0.04457 | 0.13371 |
| 4 | 0.02859 | 0.04377 | 0.01341 | 0.03008 | 0.12033 |
| 5 | 0.03346 | 0.02889 | 0.03803 | 0.02474 | 0.12370 |
| 6 | 0.03065 | 0.03540 | 0.02591 | 0.01783 | 0.10697 |

Here the exploitability does not fall. It rises to about 0.03 big blinds
and stays there, while the change of the ranges falls as it must.

So the iteration is a damped search for a fixed point without a proof.
With every class in the ranges, the one case that was measured comes
closer to an equilibrium of its values round by round and does not reach
the default target in six rounds. With classes left to the model, the one
case that was measured does not come closer. No case with more flops, more
lines or deeper stacks was measured. The mean strategy gives every round
the same weight, also the first one, which answers the model alone: in the
first case that round is a large part of the exploitability of round 2.

## `reisko verify`

Checks a pack and solves a sample of its flops again.

```sh
reisko verify packs/button.pack
reisko verify packs/button.pack --sample 10 --seed 7 --json
```

| Argument | Default | Meaning |
|---|---|---|
| `<PACK>` | required | The pack file. |
| `--sample <COUNT>` | 2 | Number of flops that are solved again. 0 leaves the accuracy check out. |
| `--all` | off | Solve every flop again. |
| `--seed <NUMBER>` | 0 | Seed of the sample of flops. |
| `--threads <COUNT>` | all cores | Number of threads that work on a flop. |
| `--allow-missed` | off | Accept flops that are above the target of the job. |
| `--max-iterations <COUNT>` | 1000 | The largest iteration limit of a job whose flops are solved again. |
| `--memory-limit <SIZE>` | 1GiB | The largest memory of the stored values of the solve of a flop, as a number of bytes with an optional unit as for `solve postflop`. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

The sample is picked with the seed, so the default checks the same two
flops of a pack on every run. `--all` or another `--seed` checks the
others.

The checks, in this order:

1. **Structure.** The header, the index, the checksum of every block, the
   manifest and the two content hashes of the manifest. A changed byte
   anywhere in the file fails here, and the checks stop.
2. **Manifest.** The settings of the manifest are a valid job. Without the
   job the checks stop.
3. **Blocks.** Every flop of the pack is a flop of the job, and every flop
   of the job is in the pack. Every flop has a block of frequencies and a
   block of values for every decision of the flop street of the betting
   tree of the job, with the number of actions of the decision, 1,176
   hands and the precision of the job. If the job asks for
   [the values at the start of the turn](#the-values-at-the-start-of-the-turn),
   every flop also has a block of them for every line of the flop that
   leads to the turn, with 98 values for each of the 1,176 hands and the
   precision of the values of the job. Each of these values is one that a
   hand can have: from 0 to the pot and both stacks of the job. A flop has
   no other block. Every block decodes, and none is stored in an encoding
   that this version does not read. The manifest states an exploitability
   for every flop.
4. **Report.** If `<PACK>.report.json` exists, it is of the same job, it
   states the date and the solver version of the manifest, it lists the
   flops of the pack, and it states the exploitability of the manifest for
   each of them. A pack without a report passes.
5. **Target.** No flop is above the target exploitability of the job.
   `generate` stores such a flop and names it. `--allow-missed` accepts
   it.
6. **Accuracy.** A sample of the flops is solved again from the job in the
   manifest, with the solver of this version.

### What accurate means

The solver is deterministic: the same job and flop give the same numbers on
every machine and with every number of threads. So a new solve gives the
numbers that `generate` stored. A flop is accurate if:

- every stored frequency is within the error of the quantization of the
  frequency that the solve gives: a part of a step of 1/256 or 1/65,536,
  depending on the number of actions;
- every stored value is within half a step of the range of the values of
  its block of the value that the solve gives;
- the same holds for every stored value at the start of the turn, if the
  job asks for these values;
- the solve reaches exactly the exploitability that the manifest states;
- the solve takes the iterations that the report states, if there is a
  report.

This shows that the pack holds what the job computes, and it catches a pack
whose numbers were changed while its checksums and hashes were kept valid.
The exploitability that is checked is that of the solved strategy before it
is stored with 8 or 16 bits. `verify` does not compute the exploitability
of the stored strategy itself. That would need a solver that takes the
strategy of the flop from the pack and solves only the later streets, which
the postflop solver does not offer yet.

A pack of another version of the solver cannot be solved again, because
another version may give other numbers. The accuracy check then fails with
a message that names both versions. `--sample 0` checks the rest. The
version of the solver holds the revision of its results, see
[`reisko resume`](#reisko-resume).

### Limits of the new solve

The job that is solved again comes from the manifest of the pack, and a
pack can come from anywhere. So the manifest does not decide how long
`verify` runs or how much memory the stored values of its solves take:

- If the job allows more iterations for a flop than `--max-iterations`,
  that is a problem, and no flop is solved again. The default is the
  default of a job file, 1,000.
- If the solve of a sampled flop needs more memory for its stored values
  than `--memory-limit`, that is a problem, and no flop is solved again.
  The memory is computed before anything is solved, as `generate` computes
  it. The default is the default of a job file, 1 GiB. The working memory
  of a solve is not counted: see [memory](#memory).

The message of the problem names the option. A pack of a job with higher
limits is checked with these options set as high as the job needs.

### Result and exit status

The result is written to standard output also for a pack that fails,
because it says what is wrong. The exit status is 1 if a check finds a
problem, and one line on standard error names the first one:

```text
error: packs/button.pack: the pack is not valid: flop 4c7dKh, node 0: the stored frequency of the hand KdAd for the action 1 is 0.25, and the solve gives 0.9907257206536688; the difference of 0.7407257206536688 is above the error of 0.001953125001 that the quantization allows
```

As text:

```text
pack: packs/tiny.pack
structure: 87329 bytes, format 1, 24 blocks of 3 flops; solver 0.1.0+results.3, generated 2026-12-23
job: tiny
report: packs/tiny.pack.report.json
target: 0.500 percent of the pot; worst flop 0.104 percent, mean 0.073 percent; 0 above the target
accuracy: 2 of 3 flops solved again, picked with the seed 0
  2c9cTc: 0.035 percent after 10 iterations; largest difference of a frequency 0.001591 (allowed 0.001953), of a value 0.001257 chips (allowed 0.001375): as stored
  3c8d8h: 0.079 percent after 10 iterations; largest difference of a frequency 0.001816 (allowed 0.001953), of a value 0.000959 chips (allowed 0.001002): as stored
result: valid
```

While flops are solved again, one line per flop is written to standard
error.

## `reisko inspect`

Shows the manifest of a pack, or a decision on a flop.

```sh
# The manifest with the job that made the pack.
reisko inspect packs/button.pack

# The first decision on a flop, for every hand of the range.
reisko inspect packs/button.pack --flop Ks7d4c

# The decision after a check and a bet, for one hand.
reisko inspect packs/button.pack --flop Ks7d4c --line check,bet:50 --hand KhKd
```

| Argument | Default | Meaning |
|---|---|---|
| `<PACK>` | required | The pack file. |
| `--flop <CARDS>` | none | The flop of the decision to show, with any suits. Without it the manifest is shown. |
| `--node <NUMBER>` | 0 | The node number of the decision in the betting tree. |
| `--line <ACTIONS>` | none | The actions that lead to the decision, in place of `--node`. |
| `--hand <CARDS>` | the range | The hand to show. Without it every hand of the range of the player who acts is shown. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

A line is the actions from the start of the flop, separated by commas:
`fold`, `check`, `call`, `bet`, `raise` or `all_in`. The chips of an action
follow a colon, as in `bet:50`. They are needed only if the decision has
more than one action of that name. The view of a decision lists its actions
with the node that each leads to, so a tree can be walked step by step. A
pack holds the decisions of the flop street only. A bet or a raise of all
chips is the all-in of the tree: `bet:400` is `all_in:400` if the decision
has no bet of 400 chips. A line is checked as for
[`evaluate`](#reisko-evaluate): an empty action, a name that is not an
action and a size of 0 chips are errors of the command line, with the exit
status 2. An action that the decision does not have is an error with the
exit status 1.

The flop and the hand are given with their real suits. The pack holds the
flop in its canonical form, and the suits of the hand are renamed with it.

If the decision cannot be shown, the message says which of three things is
the case: the pack does not hold the flop, the pack holds the flop but not
this node of it, or the pack holds the block in an encoding that this
version does not read.

```text
pack: packs/tiny.pack
flop: Ks7d4c (stored as 4c7dKh)
node 9 after check,bet:50: out_of_position acts, pot 150
  fold leads to node 10 (fold)
  call leads to node 11 (next_card)
frequencies of the actions | values of the actions in chips
hand   weight      fold      call |      fold      call
AsAh    1.000    0.0742    0.9258 |     0.000   130.134
KhKd    1.000    0.0000    1.0000 |     0.000   144.057
```

The weight is that of the hand in the range of the job. A hand that is not
in the range has the weight 0, the same frequency for every action and the
value 0. A value is the expected result of the hand in chips for the
action, from the start of the flop and with the pot at that start, as the
solver reports it.

## `reisko coverage`

Lists which flops of a situation are solved and which are missing.

```sh
reisko coverage packs/button.pack
reisko coverage packs/button-1.pack packs/button-2.pack --list
```

| Argument | Default | Meaning |
|---|---|---|
| `<PACK>...` | required | One or more pack files of one situation. |
| `--list` | off | List every missing flop in the text, also if there are more than 20. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

The flops of the packs are compared with all 1,755 strategically distinct
flops, by flop type, and with the flops that the jobs of the packs list.
Flops that more than one pack holds are listed, and so are the flops whose
manifest states an exploitability above the target of the job.

`coverage` reads the index and the manifest of a pack, not its blocks. Use
`verify` to check a pack.

Packs are of the same situation if their jobs are the same apart from the
name, the description, the flops, the license and origin, the memory limit
and whether the pack holds the values at the start of the turn. A pack of
another situation is refused with the field that differs. The result
states how many of the solved flops are in a pack with these values.

```text
pack: packs/tiny.pack
all flops: 3 of 1755 solved, 1752 missing
flops of the job: 3 of 3 solved, 0 missing
values for a safe re-solve of the turn: 0 of 3 solved flops
  rainbow: 1 of 286 solved, 285 missing
  two_tone: 0 of 858 solved, 858 missing
  monotone: 1 of 286 solved, 285 missing
  paired: 1 of 312 solved, 311 missing
  trips: 0 of 13 solved, 13 missing
missing of all flops: 1752 flops; --list shows them
target: 0.500 percent of the pot; no flop is above it
```

## `reisko diff`

Compares two packs, for example two versions of the pack of a situation.

```sh
reisko diff packs/button-v1.pack packs/button-v2.pack --top 20
```

| Argument | Default | Meaning |
|---|---|---|
| `<A>`, `<B>` | required | The two pack files. |
| `--top <COUNT>` | 10 | Number of the largest differences that are listed, for frequencies and for values. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

Three things are compared:

- **Manifest and settings.** The format version, the solver version, the
  date, the license and the origin, and every field of the two jobs, field
  by field.
- **Flops.** The flops in both packs, only in the first and only in the
  second, and the flops in both for which the manifests state another
  exploitability.
- **Numbers.** For every block that both packs hold with the same number
  of actions and hands, the decoded frequencies or values are compared.
  The result counts the numbers that differ and lists the largest
  differences with their flop, node, hand and action. Blocks that only one
  pack holds, or that have another shape, are counted. The values at the
  start of the turn are compared with the values: the node is the one at
  which the turn card is dealt, and the action is the place of the value
  among the 98 of its hand. A pack with these values and one without them
  differ in the setting `pack.turn_values` and in the blocks that only one
  of them holds.

Two packs with another precision differ in most numbers by the error of
the quantization. The exit status is 0 also if the packs differ. The field
`identical` of the JSON says whether they hold the same.

```text
a: packs/v2.pack
b: packs/v1.pack
manifest: 1 fields differ
  generated: "2027-01-01" | "2026-12-23"
settings: 1 fields differ
  solve.target: 0.002 | 0.005
flops: 2 in both, 0 only in a, 1 only in b
  only in b: 2c9cTc
blocks of the flops in both: 16 compared, 1 of them differ; 0 only in a, 0 only in b, 0 of another shape
frequencies: 2 differ, the largest difference is 0.742188
  4c7dKh node 0 hand KdAd action 0: 0.750000 | 0.007812, difference 0.742188
values: 0 differ, the largest difference is 0.000000
```

## `reisko evaluate`

Evaluates a decision for one hand against the strategy of a pack. The
numbers and the rules are those of the crate `reisko-study`.

```sh
# The player in position holds two queens after a check, and bets.
reisko evaluate packs/button.pack --flop Ks7d4c --hand QhQd --line check --select bet

# A bet of a size that the tree does not have, replaced by a size of the tree.
reisko evaluate packs/button.pack --flop Ks7d4c --hand AhAd --line check,bet:40 --translate

# A decision of the turn, against a solve that is made now.
reisko evaluate packs/button.pack --flop Ks7d4c --hand QhQd --line check,check \
    --turn 2h --turn-line check
```

| Argument | Default | Meaning |
|---|---|---|
| `<PACK>` | required | The pack file. |
| `--flop <CARDS>` | required | The flop, with its real suits. |
| `--hand <CARDS>` | required | The hand of the player who acts at the decision. |
| `--line <ACTIONS>` | the start of the flop | The actions of the flop that lead to the decision. |
| `--select <ACTION>` | none | An action of the decision. The result states what it loses against the best action. |
| `--translate` | off | Replace a bet or a raise of a size that the tree does not have by a size of the tree. With `--turn` this holds for the lines of the turn and the river, and the line of the flop has to be a line of the tree. |
| `--big-blind <CHIPS>` | none | The size of a big blind in the chips of the pack, at least 1. The loss is then stated in big blinds too. |
| `--turn <CARD>` | none | The turn card. The decision is then on the turn or the river. |
| `--turn-line <ACTIONS>` | the start of the turn | The actions of the turn that lead to the decision. |
| `--river <CARD>` | none | The river card. The decision is then on the river. |
| `--river-line <ACTIONS>` | the start of the river | The actions of the river that lead to the decision. |
| `--target <SHARE>` | 0.003 | The target exploitability of the solve of the turn, as a share of the pot. |
| `--max-iterations <COUNT>` | 1000 | The largest number of iterations of that solve. |
| `--memory-limit <SIZE>` | 1GiB | The largest memory of the stored values of that solve. |
| `--from-ranges` | off | Solve the turn from the ranges alone, also if the pack holds the values for a safe re-solve. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

A line is written as for [`inspect`](#reisko-inspect): the actions from the
start of the street, separated by commas, with the chips of an action after
a colon. The chips are needed only if the decision has more than one action
of that name. `--select` takes one action in the same form.

- A bet or a raise of all chips is the all-in of the tree, and it can be
  written with its chips under any of the three names: `bet:200` is
  `all_in:200` if 200 chips are all that the player has. The rule is that a
  step with chips stands for the action of the same chips if the decision
  has no action of the name with these chips. `evaluate`, `range`,
  `report`, `sample` and `inspect` read a line in this way.
- The field `line` of a result is the resolved line while the line is in
  the tree: every action is named as the tree names it, with its chips.
  From the first action that the tree does not have at its place, the
  field holds the actions as they were written.
- An action has at least 1 chip. An empty action, as in `check,` or
  `check,,bet`, a name that is not an action, chips for an action that
  takes none, chips that are not a number of at most 4,294,967,295 and a
  size of 0 chips are errors of the command line, with the exit status 2.
  The five commands check a line in the same way. A message for `--select`
  speaks of the selected action. A text without any action is the line of
  the first decision.

On the pack of a tiny job, with a big blind of 10 chips:

```sh
reisko evaluate packs/tiny.pack --flop Ks7d4c --hand QhQd --line check --select bet \
    --big-blind 10
```

```text
pack: packs/tiny.pack
flop Ks7d4c, hand QhQd, line check
node 1: in_position acts, pot 100
action  frequency    value
check      0.9922    0.563      best
bet:50     0.0078  -48.086  selected
value of the hand: 0.183 chips
loss of the selected action: 48.649 chips, 4.865 big blinds, 48.649 percent of the pot
reference: the stored solution; job tiny, solver 0.1.0+results.3, generated 2026-12-23, exploitability 0.104 percent of the pot
```

- The frequency of an action is how often the strategy takes it with the
  hand. The value of an action is the expected result of the hand in chips
  for the action, from the start of the flop and with the pot at that start.
- The best action is the one with the highest value, and the first of them
  if several have it. The value of the hand is the values of the actions
  weighted with their frequencies.
- The loss of the selected action is the value of the best action less its
  own value. It is never negative. The command states numbers only. What
  counts as a mistake is for the reader to decide.
- The reference says what the numbers come from and how accurate that is:
  the exploitability that the solve of the flop reached, as the manifest of
  the pack states it.

### Spots that are not covered

A pack answers for the flops that it holds, for the decisions of the flop
and for the hands of its ranges. For every other spot the result says
"not covered" with the reason, and the exit status is 0. The command never
answers with a nearby spot instead.

| Reason | Meaning |
|---|---|
| `flop` | The pack does not hold the flop. |
| `line` | An action of the line is not an action of the tree at its place, or the line stops before the card of the next street. The result names the street and the place. |
| `after_the_flop` | The line leaves the flop. Give `--turn` to evaluate a later decision. |
| `hand` | The hand is not in the range of the player who acts. |
| `selected` | The selected action is not an action of the decision. |
| `unsupported` | The pack holds the decision in an encoding that this version does not read. |
| `unreached` | With `--turn`: no hand of a player takes the line of the flop. |
| `unreached_by_one_player` | With `--turn`, on a pack with the values at the start of the turn: the stored strategy takes the line of the flop with one player and never with the other. The pack holds no range of the other player there. A safe re-solve of the one player is not made, because the stored strategy below such a line is not learned and the re-solve would only hand it back: see [what a safe re-solve does not do](#what-a-safe-re-solve-does-not-do). With `--from-ranges` the reason is `unreached`. |
| `ended` | With `--turn`: the line ends the hand, or goes on where the tree has no decision. |
| `river` | With `--turn`: the decision is on the river, and `--river` was not given. |

With `--translate`, a bet or a raise of a size that the tree does not have
counts as a size of the tree: the smallest size for a smaller bet, the
largest for a larger one, and between two sizes the one that the
pseudo-harmonic mapping of Ganzfried and Sandholm (IJCAI 2013) gives the
larger probability. The result lists every translation and is marked as
approximate, because its numbers belong to the translated spot.

Some arguments are errors and not spots: a card that is given twice, an
action without chips that fits more than one action of the decision or
none, and a pack that cannot be read. The exit status is then 1.

With `--turn`, `--translate` holds for the lines of the turn and the river
only. The solve of the turn starts from the hands that take the line of the
flop, so that line has to be a line of the tree. A size of the line of the
flop that would need translating is then an error too, with the exit status
1 and a message that names `--translate`. Without `--translate` such a line
is not covered, as on the flop.

### Decisions of the turn and the river

A pack holds the decisions of the flop. With `--turn` the command solves
the rest of the hand now: it takes the hands with which the stored strategy
brings both players to the turn, each with how often it takes the line of
the flop, and solves the turn and the river with the betting tree of the
job. The line of the flop must lead to the turn.

There are two kinds of this solve. The result names the one that was made
as the kind of its reference, and the text says it in words.

- **A safe re-solve.** If the pack holds
  [the values at the start of the turn](#the-values-at-the-start-of-the-turn),
  the turn is re-solved with them. The strategy of a player is solved in a
  game in which the other player holds every hand of the range of the job
  and may take the stored value of the hand instead of playing on. The
  method is the re-solving of Burch, Johanson and Bowling (2014). It gives
  the strategy of one player at a time, so the command makes two solves.
- **A solve from ranges.** Without the values, or with `--from-ranges`,
  the turn is solved from the ranges alone. This is not a safe re-solve.
  Its strategy is a best reply to the ranges as they are, and it can
  differ from what the full solution would play on the turn. Nothing
  bounds how much it can be exploited by a player who plays the flop in
  another way than the stored strategy. The reference states the
  exploitability that the solve reached within its own game, its
  iterations and whether it reached its target.

Values are counted from the start of the turn, with the pot at that point.

The solve stops at its target or at the iteration limit, and it is refused
if its stored values need more than the memory limit. A safe re-solve holds
three games at a time, and the limit is for the sum of their stored values.
The working memory of the solves is not counted: see [memory](#memory). The
command sets no time limit.

With `--river`, the line of the turn must lead to the river. A line of the
turn that stops at a decision does not. The result then has the reason
`line` with the street `turn`, whatever `--river-line` and `--select` say,
and it writes the line of the river as it was given.

#### What a safe re-solve guarantees

Played after the stored strategy of the flop, the re-solved strategy of a
player cannot be exploited more than the stored solution, up to a slack. On
a turn that is reached, the other player can win more than against the
stored solution by at most:

- twice the accuracy of the re-solve. A solve that reached its target is
  accurate to the target times the pot at the start of the turn. With the
  default `--target` of 0.003 the slack is 0.6 percent of the pot of the
  turn, on every turn;
- the error of the stored numbers: half a step of the precision of a value
  over the range of the values of its block, and the error of the stored
  frequencies.

So a safe re-solve with the default target can be more exploitable than
the stored solution, and more than a solve from ranges with the same
target. [Decision record 0020](decisions/0020-values-for-safe-re-solving-are-a-setting-of-the-job.md)
has measured numbers for both. A smaller `--target` makes the slack
smaller and the solve longer.

#### The numbers of a safe re-solve

The two strategies are put into the game from the ranges at the start of
the turn. The frequencies and the values of the result are those of the two
strategies played against each other there. The value of an action is the
value against the re-solved strategy of the other player. A safe strategy
need not be a best response to that strategy, so actions that a hand mixes
can differ in value, and the loss of a selected action is measured in the
same way. The text says so in the line `values: ...`.

The reference states two numbers, each under its own name:

- `re_solve_accuracy_share`, in the text "accuracy of the re-solve in its
  own game": the larger exploitability of the two solves, each in its game
  with the choice to take the stored value. The target is compared with
  this number, `converged` and the iterations belong to it, and the slack
  above follows from it.
- `exploitability_share`, in the text "exploitability of the two
  strategies against each other from the ranges": half of what both
  players gain together, each with a best response on the turn and the
  river, in the game that the frequencies and the values are of. A safe
  re-solve does not minimize this number. It can be far above the target:
  for a solution of the flop that stopped far from its target, 0.6
  percent of the pot where the accuracy was 0.002 percent.

For a solve from ranges the two are the same game, and
`re_solve_accuracy_share` is `null`.

#### What a safe re-solve does not do

- If the stored strategy takes the line of the flop with one player and
  never with the other, the spot is not covered, with the reason
  `unreached_by_one_player`. The pack holds no range of the other player
  there. It does hold what a safe re-solve of the one player needs, and
  that re-solve is not made, because it has no use. On every pack that
  was measured, the stored strategy below such a line is the uniform one:
  every action with the same frequency, which is what a solver holds where
  it has learned nothing. The stored values of the other player are best
  response values against that strategy. A re-solve
  starts with the uniform strategy, which meets these values at once, and
  it would hand that strategy back as a safe re-solve that reached its
  target.
  [Decision record 0024](decisions/0024-a-line-of-one-player-stays-not-covered.md)
  has the numbers.
- A pack whose job states the values and that lacks the block of a line is
  damaged. The command fails with a message that says so, and does not
  fall back to a solve from ranges. `--from-ranges` still solves.
- A stored value that no hand can have is an error of the same kind: one
  that is not finite, below 0, or above the pot and both stacks of the
  job. `verify` makes the same check on every block of these values.

## `reisko range`

Shows the range of the player who acts at a decision of a flop.

```sh
reisko range packs/button.pack --flop Ts9s2s --line check
```

| Argument | Default | Meaning |
|---|---|---|
| `<PACK>` | required | The pack file. |
| `--flop <CARDS>` | required | The flop, with its real suits. |
| `--line <ACTIONS>` | the start of the flop | The actions of the flop that lead to the decision. |
| `--hands` | off | List every hand of the range too. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

```text
pack: packs/tiny.pack
flop Ts9s2s, line check
node 1: in_position acts, pot 100, weight of the range 16.000
how the range takes each action
action  frequency    made    draw  nothing
check      0.9204  0.8003  0.0000   0.1997
bet:50     0.0796  0.9540  0.0000   0.0460
by hand class: frequencies of the actions | values in chips
class  hands  weight   check  bet:50  |   check  bet:50
AQs        4   4.000  0.7402  0.2598  |  28.847  29.442
QQ         6   6.000  0.9805  0.0195  |  23.919  17.012
JJ         6   6.000  0.9805  0.0195  |  24.778  18.446
```

- The weight of a hand at the decision is its weight in the range of the
  job times how often the player takes the earlier actions of the line with
  it. The numbers of a hand class are the means of its hands, weighted with
  these weights.
- Every hand is in one of three groups. `made` is a pair or better beyond
  what the flop holds on its own. `draw` is no made hand and a draw to a
  flush or a straight that needs one card. `nothing` is the rest.
- The summary states how often the range takes each action, and the shares
  of the three groups among the hands that take it.
- `--hands` lists every hand with its group, what it has made and what it
  draws to. The groups belong to hands. A hand class can have hands of more
  than one group, so a class has no group.

A decision that the pack does not cover is a result with its reason, as for
`evaluate`. Sizes are not translated here.

## `reisko report`

Reports a decision across all flops of a pack.

```sh
reisko report packs/button.pack --line check
```

| Argument | Default | Meaning |
|---|---|---|
| `<PACK>` | required | The pack file. |
| `--line <ACTIONS>` | the start of the flop | The actions of the flop that lead to the decision. |
| `--flops` | off | List every flop of the pack too. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

```text
pack: packs/tiny.pack
line check
node 1: in_position acts, pot 100
frequencies of the actions and the mean value in chips
flops           in pack  stand for   check  bet:50   value
all                   3         40  0.9850  0.0150   6.673
paired yes            1         12  0.9922  0.0078  11.125
paired no             2         28  0.9819  0.0181   4.765
suits rainbow         2         36  0.9922  0.0078   4.335
suits monotone        1          4  0.9204  0.0796  27.716
connected no          3         40  0.9850  0.0150   6.673
high_card K           1         24  0.9922  0.0078   0.940
high_card T           1          4  0.9204  0.0796  27.716
high_card 8           1         12  0.9922  0.0078  11.125
```

- A row states how often each action is taken at the decision and the mean
  value of a hand there, over a set of flops.
- A flop of the pack stands for the actual flops that differ from it only
  by the names of the suits, and it counts with their number. A hand counts
  with its weight at the decision, as in `range`. A flop is not weighted
  with how often the other player takes the line on it.
- The flop types are flops with a pair and without one, flops of three
  suits (`rainbow`), two suits (`two_tone`) and one suit (`monotone`),
  connected flops and the others, and the flops by their highest card. A
  flop is connected if it has three ranks that one straight holds, such as
  9-8-6 or A-3-2. A type that no flop of the pack has is left out.

## `reisko sample`

Draws spots from a pack with a seed, for example for a drill.

```sh
# Ten spots from the whole pack.
reisko sample packs/button.pack --seed 7

# Difficult decisions of the player in position after a check, on flops without a pair.
reisko sample packs/button.pack --count 20 --seed 7 --position ip --line check \
    --paired false --max-gap 0.02
```

| Argument | Default | Meaning |
|---|---|---|
| `<PACK>` | required | The pack file. |
| `--count <COUNT>` | 10 | The number of spots to draw, at most 10,000. |
| `--seed <NUMBER>` | 0 | The seed of the draws. |
| `--position <PLAYER>` | both | Only decisions of this player: `oop` or `ip`. |
| `--line <ACTIONS>` | every line | Only decisions after this line of the flop. It can be given more than once. A line that leads to no decision of the flop is an error. |
| `--paired <BOOL>` | both | Only flops with a pair (`true`) or without one (`false`). |
| `--monotone <BOOL>` | both | Only flops of one suit (`true`) or of two or three suits (`false`). |
| `--connected <BOOL>` | both | Only connected flops (`true`) or the others (`false`). |
| `--high-card <RANKS>` | every rank | Only flops whose highest card is this rank, such as `K`, or in this span, such as `T-A`. |
| `--min-gap <SHARE>` | 0 | The smallest gap between the values of the two best actions, as a share of the pot. |
| `--max-gap <SHARE>` | none | The largest such gap. It is not below `--min-gap`. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

```text
--flop 3c8d8h --hand QsQh --line check   # gap 25.431 percent of the pot
--flop 2c9cTc --hand QdQc --line bet:50  # gap 13.582 percent of the pot
--flop 3c8d8h --hand QsQh --line check   # gap 25.431 percent of the pot
--flop 3c8d8h --hand JdJc --line check   # gap 25.431 percent of the pot
```

Every line is a spot as arguments of `evaluate`: the flop as the pack holds
it, the hand, and the line if the decision is not the first one. The gap is
the difference between the values of the two best actions for the hand, as
a share of the pot at the decision. A small gap is a difficult spot. With
`--min-gap` or `--max-gap`, a decision with one action is not drawn.

A spot is drawn in three steps: a flop in proportion to the number of
actual flops that it stands for, a decision with equal probability, and a
hand in proportion to its weight at the decision. The same pack, arguments
and seed give the same spots. A spot can be drawn more than once. If the
filters accept no spot or too few, fewer spots are written, and the text
says so in a last line.

Every `--line` is checked against the betting tree before anything is
drawn. A line with an action that the tree does not have at its place, or
a line that ends the betting of the flop, leads to no decision. The command
then fails with the exit status 1 and the reason, as it would find no spot.
A smallest gap above the largest gap is an error of the command line, with
the exit status 2.

## `reisko bench`

Measures speed and memory on this machine.

```sh
# Less than a minute.
reisko bench --quick

# The river and the turn of the reference game, solved to the target of a
# live solve on one thread.
reisko bench --case reference-river --case reference-turn --target 0.005 --threads 1

# All cases, with room for the flops without raises.
reisko bench --memory-limit 4GiB --json
```

| Argument | Default | Meaning |
|---|---|---|
| `--quick` | off | Time a few iterations of the turn and the flop instead of solving them. |
| `--case <CASE>` | all | A case to run: `reference-river`, `reference-turn`, `reference-flop`, `reference-flop-no-raises`, `river`, `turn`, `flop` or `lookup`. It can be given more than once. |
| `--threads <COUNT>` | all cores | Number of threads that work on a subgame. |
| `--target <SHARE>` | 0.003 | Target exploitability of a solve as a share of the pot. |
| `--memory-limit <SIZE>` | 1GiB | Largest memory of the stored values of a subgame, as for `solve postflop`. |
| `--json`, `--pretty` | off | Write the result as JSON, on one line or indented. |

The cases are the subgames of [the benchmarks](BENCHMARKS.md) and lookups
in a pack. The subgames are one hand of a single-raised pot between the
button and the big blind at 100 big blinds, with a big blind of 100 chips.

The cases that start with `reference-` are the
[reference game](BENCHMARKS.md#the-reference-game) that the speed targets
refer to. Its tree is the default tree with one raise per street instead of
three. The cases `river`, `turn` and `flop` have the default tree. They were
measured before the reference game was defined, and they keep their names.

| Case | What runs |
|---|---|
| `reference-river` | The big blind against the button on `Ks 7d 4c 3h 2s` with the reference tree: a pot of 550 chips and 9,750 behind, and the ranges of the flop. |
| `reference-turn` | The turn of a live solve on `Ks 7d 4c 3h` with the reference tree. On the flop the big blind checked, the button bet 182 chips and the big blind called: a pot of 914 chips and 9,568 behind, and the ranges with which both players reach the turn. |
| `reference-flop` | The ranges of the flop on `Ks 7d 4c` with the reference tree. The big blind checks first. It needs 15.4 GB. |
| `reference-flop-no-raises` | The same flop with two bet sizes and the all-in, without raises. It needs 1.5 GB. |
| `river` | The ranges and the pot of `reference-river` with the default tree. |
| `turn` | The ranges and the pot of the flop on `Ks 7d 4c 3h` with the default tree. |
| `flop` | The ranges of the flop on `Ks 7d 4c` with two bet sizes and the all-in, without raises. The big blind can bet first. It needs 3 GB. |
| `lookup` | A pack with made-up numbers for 60 flops is written to a new directory in the temporary directory of the system, opened, and read with 20,000 lookups of frequencies and of values, or 2,000 in a quick run. The pack and the directory are removed. |

A subgame is solved to `--target`, and the result gives the iterations,
the time and the time per iteration with its checks of the exploitability.
The default target is 0.3 percent of the pot, the default for stored data.
A live solve has a default of 0.5 percent, which is `--target 0.005`. With
`--quick` only the two rivers are solved. For the turns and the flops two
iterations and one check are timed instead, and the result gives the time
of one iteration and of one check.

The memory of the stored values of a solve is computed before it starts. A
subgame that needs more than `--memory-limit` for them is not run, and the
result says what they need. The three flops need more than the default
limit, so they do not run with it. Solved to the target, the turn of the
reference game takes seconds to tens of seconds, the turn with the default
tree and the flops without raises take minutes. See
[the benchmarks](BENCHMARKS.md) for the times on one machine.

The pack of the lookups goes into a directory that the run creates:
`reisko-bench-<number>-<counter>`, with the number of the process. A name
that exists is not used, the run takes the next counter. No file is opened
at a name that existed before the run.

The directory is created before the first case when the lookups are among
the cases. A temporary directory that cannot be used is then an error at
once, before any subgame is solved. The run removes the directory and the
pack when it ends, also if a case fails. A run that is killed cannot do
that: it can leave the directory behind, with the file `lookup.pack` in it
or empty. Such a directory is not used again, and it is safe to delete.

The result states the machine: the name of the processor and the memory, as
`/proc/cpuinfo` and `/proc/meminfo` give them, and the number of logical
processors that the process can use. A core with two threads counts as two
logical processors. On a system without these files the processor and the
memory are unknown. The
peak memory of the process after each subgame comes from
`/proc/self/status`. It never falls, so after the first subgame it is the
largest of the cases so far. It is the memory of the whole process: the
stored values of the solve and what the solve holds on top of them, which
`--memory-limit` does not count. See [memory](#memory).

The times are those of the machine at that moment. A machine that does
other work at the same time gives longer times. Use a build with
`--release` for numbers that can be compared. The text shows every time
with three significant digits, and the JSON has the full numbers.

```text
machine: Intel(R) N95, 4 logical processors, 14.86 GiB of memory
reisko 0.1.0, quick run, 2 threads, memory limit 1.00 GiB
reference-river: board Ks7d4c3h2s, pot 550 and 9750 behind, 422 and 511 hands, 57 nodes, 0.2 MiB of stored values
  solved to 0.283 percent of the pot in 250 iterations and 0.0695 s, 0.000278 s per iteration with its checks
  peak memory of the process so far: 6.2 MiB
reference-turn: board Ks7d4c3h, pot 914 and 9568 behind, 412 and 518 hands, 270 nodes, 39.9 MiB of stored values
  0.0690 s per iteration and 0.0723 s per check of the exploitability, from 2 iterations
  peak memory of the process so far: 51.0 MiB
reference-flop: board Ks7d4c, pot 550 and 9750 behind, 437 and 527 hands, 2106 nodes, 14.35 GiB of stored values
  not run: the solve needs 15405382840 bytes, above the memory limit of 1073741824 bytes
reference-flop-no-raises: board Ks7d4c, pot 550 and 9750 behind, 437 and 527 hands, 234 nodes, 1.40 GiB of stored values
  not run: the solve needs 1498135976 bytes, above the memory limit of 1073741824 bytes
river: board Ks7d4c3h2s, pot 550 and 9750 behind, 422 and 511 hands, 207 nodes, 0.7 MiB of stored values
  solved to 0.293 percent of the pot in 300 iterations and 0.469 s, 0.00156 s per iteration with its checks
  peak memory of the process so far: 51.0 MiB
turn: board Ks7d4c3h, pot 550 and 9750 behind, 429 and 518 hands, 1716 nodes, 255.4 MiB of stored values
  0.420 s per iteration and 0.507 s per check of the exploitability, from 2 iterations
  peak memory of the process so far: 307.4 MiB
flop: board Ks7d4c, pot 550 and 9750 behind, 437 and 527 hands, 459 nodes, 2.78 GiB of stored values
  not run: the solve needs 2982936048 bytes, above the memory limit of 1073741824 bytes
lookup: pack of 3.3 MiB with 480 blocks of 60 flops, opened in 154 microseconds
  41.7 microseconds per lookup of frequencies and 41.9 of values, from 2000 lookups each
```

This is the output of one run of `reisko bench --quick --threads 2` on
2026-12-26, on a machine that did much other work, at a load average of 13.
It is here for the form of the output, not for its numbers.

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
    "max_iterations": 1000,
    "check_interval": null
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
| `settings.check_interval` | When the exploitability was checked: the count of `--check-interval` for a check at every multiple of that number of iterations, or `null` for the predicted checks, which are the default. Both schedules also check at the iteration limit. |
| `report.iterations` | The number of iterations that were run. |
| `report.converged` | `true` if the target was reached. `false` if the iteration limit ended the solve first: the command then also writes a line on standard error. |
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

### Preflop

The result of `reisko solve preflop --stack 2000 --line raise --pretty`,
with the lists shortened:

```json
{
  "schema": 1,
  "kind": "preflop",
  "settings": {
    "stacks": [2000, 2000],
    "small_blind": 50,
    "big_blind": 100,
    "ante": 0,
    "straddle": null,
    "limp": false,
    "all_in": true,
    "open_sizes": [2.5],
    "three_bet_sizes": [3.0],
    "four_bet_sizes": [2.3],
    "per_caller": 1.0,
    "max_nodes": 2000000,
    "payouts": null,
    "other_stacks": [],
    "position_edge": 0.0,
    "rake": 0.0,
    "rake_cap": null,
    "target": 0.001,
    "max_iterations": 5000,
    "deals": null,
    "seed": null
  },
  "tree": { "nodes": 23, "decisions": 8, "folds": 8, "showdowns": 4, "flops": 3 },
  "report": {
    "solver": "classes",
    "iterations": 50,
    "converged": true,
    "unit": "chips",
    "values": [-12.842681028553345, 12.842681028553288],
    "gains": [0.09123012710008638, 0.06736361770698096],
    "exploitability": 0.07929687240353367,
    "leaves": { "exact": 12, "solved": 0, "modeled": 3 },
    "flop_values": "modeled"
  },
  "hands": ["AA", "AKs", "AQs", "..."],
  "decisions": [
    {
      "node": 2,
      "seat": 1,
      "line": [{ "action": "raise", "amount": 250 }],
      "pot": 350,
      "actions": [
        { "action": "fold", "amount": null },
        { "action": "call", "amount": null },
        { "action": "raise", "amount": 750 },
        { "action": "all_in", "amount": 2000 }
      ],
      "frequencies": [
        [5.824111822947003e-6, 5.8241118229470055e-6, "..."],
        [5.824111822947003e-6, 5.8241118229470055e-6, "..."],
        [0.025945300885844274, 0.0016969794856227921, "..."],
        [0.9740430508905098, 0.9982913722907314, "..."]
      ],
      "values": [
        [-100.0, -100.0, "..."],
        [176.06728318054172, 84.49976861573873, "..."],
        [530.7399567872784, 254.43948137829528, "..."],
        [539.9129655707775, 269.0103327447554, "..."]
      ]
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `settings` | The settings that the result depends on, with the defaults filled in. `payouts` is `null` when a stack is worth its chips. `rake_cap` is `null` for a rake without a cap. `deals` and `seed` are `null` for two players. The number of threads and the memory limit do not change the result and are not listed. |
| `tree` | The number of nodes of the betting tree, and how many of them are decisions, folds, showdowns and flops. |
| `report.solver` | `classes` for two players, who are solved on the 169 hand classes, and `sample` for three or more, who are solved on sampled deals. `evaluated` in a file that `reisko iterate` writes for a strategy that it evaluated and did not solve: the result then states no iterations. |
| `report.iterations`, `report.converged` | The iterations that were run, and whether the target was reached. |
| `report.unit` | `chips`, or `prize_equity` with `--payouts`. It is the unit of the values, the gains and the exploitability. |
| `report.values` | What each seat wins or loses per hand on average. |
| `report.gains` | What each seat gains by switching to its best strategy while the others keep theirs. |
| `report.exploitability` | For two players the mean of the two gains. For three or more players the largest gain. |
| `report.leaves` | How the ends of the lines were valued: `exact` for folds and showdowns, `solved` for flops valued by solved play, `modeled` for flops valued by a model. |
| `report.flop_values` | `none` if no line reaches the flop, `modeled` if the flops are valued by the equity model. `solved` and `mixed` are for sources of values that this command does not offer yet. |
| `hands` | The names of the 169 hand classes, in the order of the frequencies and the values. |
| `decisions[]` | Every decision of the tree in the order of its nodes, or the one decision of `--line`. |
| `decisions[].node`, `.seat`, `.pot` | The number of the node, the seat that acts, and the chips in the pot with the antes. |
| `decisions[].line` | The actions that lead to the decision from the start of the hand. `amount` is the chips that the bet of the player totals after a raise or an all-in, and `null` for the other actions. |
| `decisions[].actions` | The actions of the decision, in the order of the tree. |
| `decisions[].frequencies` | One list per action: how often each hand class takes the action. The frequencies of a class sum to one over the actions. |
| `decisions[].values` | One list per action: the value of the action for each hand class, in the unit of the report. It is what the player wins or loses on average from the start of the hand, with the blinds and antes that the player posted counted as lost. |

A result with every decision of a large tree is large: 169 frequencies and
169 values for every action of every decision.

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
    "manifest_bytes": 1364,
    "pack_bytes": 200756,
    "turn_values": false,
    "turn_value_blocks_per_flop": 3,
    "turn_value_bytes_per_flop": 691656,
    "pack_bytes_without_turn_values": 200756,
    "pack_bytes_with_turn_values": 2275724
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
| `flops.types[].memory_bytes` | The mean memory of the stored values of the measured flops of the type. |
| `flops.types[].seconds_per_iteration`, `seconds_per_check` | The mean time of one iteration and of one check of the exploitability on the measured flops of the type. `null` without calibration. |
| `flops.measurements[]` | Each measured flop in the order of the job, with its type, the hands of each player that hold no card of the flop, the memory of the stored values of its solve and the times that were measured. |
| `memory.limit_bytes` | The memory limit of the job. |
| `memory.largest_measured_bytes`, `largest_measured_flop` | The largest memory of the stored values among the measured flops, and its flop. |
| `memory.upper_bound_bytes` | The largest upper bound over all flops of the job. No flop stores more. |
| `storage.frequency_bits`, `storage.value_bits` | The precision of the pack. |
| `storage.blocks_per_flop` | The number of blocks of one flop: two for every decision of the flop street, and one for every line to the turn if the job asks for the values at the start of the turn. |
| `storage.bytes_per_flop` | The bytes of these blocks and of their entries in the index. |
| `storage.manifest_bytes` | The length of the manifest, close but not exact. |
| `storage.pack_bytes` | The size of the pack: the header of 96 bytes, the bytes of all flops and the manifest. |
| `storage.turn_values` | Whether the job asks for the values at the start of the turn. |
| `storage.turn_value_blocks_per_flop`, `turn_value_bytes_per_flop` | The blocks of these values for one flop, one for every line of the flop that leads to the turn, and their bytes with their entries in the index. They are stated also for a job that does not ask for the values. |
| `storage.pack_bytes_without_turn_values`, `pack_bytes_with_turn_values` | The size of the pack without and with these values. `pack_bytes` is the one of the two that the job asks for. |
| `time.calibrated` | `false` with `--no-calibration`. |
| `time.calibration_iterations` | The iterations that were timed on each measured flop. 0 without calibration. |
| `time.threads` | The number of threads that the calibration used. |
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
  "pack_bytes": 87329,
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
| `work` | The path of the work directory. `null` when it was removed. It is the path also for a finished job whose work directory could not be removed. |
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

### Verify

```json
{
  "schema": 1,
  "kind": "verify",
  "pack": "packs/tiny.pack",
  "valid": true,
  "problem_count": 0,
  "problems": [],
  "structure": {
    "bytes": 87329,
    "format_version": 1,
    "solver_version": "0.1.0+results.3",
    "generated": "2026-12-23",
    "job": "tiny",
    "flops": 3,
    "blocks": 24
  },
  "report": "packs/tiny.pack.report.json",
  "target": {
    "target": 0.005,
    "worst": 0.0010440236189766387,
    "mean": 0.0007288023227469499,
    "missed": []
  },
  "accuracy": {
    "seed": 0,
    "sampled": 1,
    "of": 3,
    "threads": 2,
    "flops": [
      {
        "flop": "2c9cTc",
        "iterations": 10,
        "exploitability_share": 0.0003498840636107836,
        "largest_frequency_difference": 0.0015907863,
        "frequency_bound": 0.001953125001,
        "largest_value_difference": 0.0012573242,
        "value_bound": 0.001375,
        "accurate": true
      }
    ]
  }
}
```

The numbers of the example are shortened.

| Field | Meaning |
|---|---|
| `kind` | `"verify"`. |
| `valid` | `true` if no check found a problem. |
| `problem_count` | The number of problems. |
| `problems[]` | The first 50 problems: the `check` that found it (`structure`, `manifest`, `blocks`, `report`, `target` or `accuracy`), the `flop` and the `node` if it is about one, and the `reason`. |
| `structure` | What the pack is. `null` if the file is not a valid pack. `job` is `null` if the settings are not a job. |
| `report` | The path of the report that was read. `null` if there is none. |
| `target` | The target of the job, the worst and the mean exploitability that the manifest states, and the flops above the target. |
| `accuracy` | The flops that were solved again. `null` if none was. |
| `accuracy.sampled`, `accuracy.of` | The number of flops that were solved again, and the number of flops they were picked from: those whose blocks passed the checks. |
| `accuracy.flops[].iterations`, `exploitability_share` | What the new solve took and reached. |
| `accuracy.flops[].largest_frequency_difference`, `frequency_bound` | The largest difference between a stored frequency and the solved one, and the error that the quantization allows. |
| `accuracy.flops[].largest_value_difference`, `value_bound` | The same for the values, in chips, with the values at the start of the turn if the job asks for them. The bound is the largest of the blocks of the flop. |
| `accuracy.flops[].accurate` | `true` if the flop passed. |

### Inspect

The manifest of a pack:

```json
{
  "schema": 1,
  "kind": "manifest",
  "pack": "packs/tiny.pack",
  "format_version": 1,
  "solver_version": "0.1.0+results.3",
  "generated": "2026-12-23",
  "license": "CC-BY-4.0",
  "origin": { "generated_by": "Example Lab", "job": "tiny.json" },
  "content": { "index_sha256": "8427...", "blocks_sha256": "185c..." },
  "flops": 3,
  "blocks": 24,
  "turn_values": false,
  "exploitability_share": {
    "target": 0.005,
    "worst": 0.0010440236189766387,
    "mean": 0.0007288023227469499,
    "above_target": 0
  },
  "job": { "schema": 1, "name": "tiny", "...": "..." }
}
```

`job` is the full job of the manifest. `turn_values` says whether the pack
holds the values at the start of the turn, as its job states it. The text
has the line `values for a safe re-solve of the turn: stored` or
`not stored` for it. `exploitability_share` is `null` for a pack without
flops.

A decision:

```json
{
  "schema": 1,
  "kind": "decision",
  "pack": "packs/tiny.pack",
  "flop": "Ks7d4c",
  "canonical_flop": "4c7dKh",
  "node": 9,
  "line": [
    { "action": "check", "amount": null },
    { "action": "bet", "amount": 50 }
  ],
  "player": "out_of_position",
  "pot": 150,
  "actions": [
    { "action": "fold", "amount": null, "node": 10, "leads_to": "fold", "stored": false },
    { "action": "call", "amount": null, "node": 11, "leads_to": "next_card", "stored": false }
  ],
  "hands": [
    { "hand": "KhKd", "weight": 1.0, "frequencies": [0.0, 1.0], "values": [0.0, 144.057] }
  ]
}
```

| Field | Meaning |
|---|---|
| `flop`, `canonical_flop` | The flop as it was given, and as the pack holds it. |
| `node` | The node number of the decision in the betting tree. |
| `line` | The actions that lead to the decision from the start of the flop. |
| `player`, `pot` | Who acts, and the chips in the pot. |
| `actions[]` | The actions of the decision, the `node` that each leads to, what happens there (`decision`, `next_card`, `fold` or `showdown`), and whether the pack holds that node. |
| `hands[]` | The hand that was asked for, or every hand of the range of the player who acts that holds no card of the flop. `frequencies` and `values` have one number for every action. |

### Coverage

```json
{
  "schema": 1,
  "kind": "coverage",
  "packs": ["packs/tiny.pack"],
  "all": { "count": 1755, "solved": 3, "missing": 1752 },
  "job": { "count": 3, "solved": 3, "missing": 0 },
  "types": [
    { "type": "rainbow", "count": 286, "solved": 1, "missing": 285 },
    "..."
  ],
  "missing": ["2c2d2h", "..."],
  "missing_of_job": [],
  "more_than_once": [],
  "with_turn_values": 0,
  "target": 0.005,
  "missed_target": []
}
```

| Field | Meaning |
|---|---|
| `all` | All strategically distinct flops: how many the packs hold and how many they do not. |
| `job` | The same for the flops that the jobs of the packs list. |
| `types[]` | The same for the flops of each flop type. |
| `missing`, `missing_of_job` | The flops that no pack holds, of all flops and of the flops of the jobs. |
| `more_than_once` | The flops that more than one pack holds. |
| `with_turn_values` | The number of solved flops that a pack holds with the values at the start of the turn. |
| `target` | The target exploitability of the job. |
| `missed_target[]` | The flops whose manifest states an exploitability above the target, with that exploitability. |

### Diff

```json
{
  "schema": 1,
  "kind": "diff",
  "a": "packs/v1.pack",
  "b": "packs/v2.pack",
  "identical": false,
  "manifest": [{ "field": "generated", "a": "2026-12-23", "b": "2027-01-01" }],
  "settings": [{ "field": "solve.target", "a": 0.005, "b": 0.002 }],
  "flops": { "both": 2, "only_a": ["2c9cTc"], "only_b": [], "other_exploitability": [] },
  "blocks": { "compared": 16, "different": 1, "only_a": 0, "only_b": 0, "other_shape": 0 },
  "frequencies": {
    "different": 2,
    "largest": 0.7421875,
    "differences": [
      {
        "flop": "4c7dKh",
        "node": 0,
        "hand": "KdAd",
        "action": 0,
        "a": 0.0078125,
        "b": 0.75,
        "difference": 0.7421875
      }
    ]
  },
  "values": { "different": 0, "largest": 0.0, "differences": [] }
}
```

| Field | Meaning |
|---|---|
| `identical` | `true` if the manifests, the flops and all blocks are the same. |
| `manifest[]`, `settings[]` | The fields that differ, with the value in each pack. A field that a pack does not have is `null` there. A list is compared as a whole. |
| `flops` | The number of flops in both packs, the flops in one pack only, and the flops in both with another exploitability in the manifest. |
| `blocks.compared` | Blocks of the shared flops that both packs hold in the same shape. `different` of them have other bytes. |
| `blocks.only_a`, `only_b`, `other_shape` | Blocks of the shared flops that one pack does not hold, or that have another number of actions or hands. Their numbers are not compared. |
| `frequencies`, `values` | The number of numbers that differ, the largest difference, and the largest differences with their flop, node, hand and action, the largest first. `action` counts the actions of the decision from 0. |

### Split and merge

```json
{
  "schema": 1,
  "kind": "split",
  "job": "tiny",
  "flops": 3,
  "parts": [
    { "file": "parts/tiny.part-1-of-2.json", "flops": 2 },
    { "file": "parts/tiny.part-2-of-2.json", "flops": 1 }
  ]
}
```

```json
{
  "schema": 1,
  "kind": "merge",
  "job": "tiny",
  "pack": "packs/tiny.pack",
  "report": "packs/tiny.pack.report.json",
  "pack_bytes": 87329,
  "parts": 2,
  "flops": 3,
  "solver_version": "0.1.0+results.3",
  "generated": "2026-12-23",
  "exploitability_share": {
    "target": 0.005,
    "worst": 0.0010440236189766387,
    "mean": 0.0007288023227469499
  },
  "missed": []
}
```

| Field | Meaning |
|---|---|
| `parts[]` of `split` | The job file of each part and the number of its flops. |
| `pack`, `pack_bytes` | The pack that `merge` wrote and its size. |
| `report` | The report that was put together. `null` if a part has no report. |
| `parts`, `flops` | The number of packs that were put together, and the number of flops of the pack. |
| `solver_version`, `generated` | The version of the solver of the parts and the date, as the manifest records them. |
| `exploitability_share` | The target of the job, and the worst and the mean exploitability of the flops. |
| `missed` | The flops above the target, in the order of the job. |

### Iterate

```json
{
  "schema": 1,
  "kind": "iterate",
  "name": "example",
  "work": "iteration",
  "complete": true,
  "stopped": "round_limit",
  "target": 0.01,
  "round_limit": 2,
  "flops": { "count": 2, "population": 2, "chosen": "list", "seed": null },
  "rounds": [
    {
      "round": 2,
      "preflop": {
        "iterations": 70,
        "converged": true,
        "exploitability": 8.073428842420683e-05
      },
      "exploitability": 0.15545724803057787,
      "gains": [
        0.15770958230660106,
        0.1532049137545547
      ],
      "change": {
        "largest": 0.49999607645542826,
        "mean": 0.13990301709841277
      },
      "distance": {
        "largest": 0.9999921529108565,
        "mean": 0.2798060341968256
      },
      "sampling": null,
      "stopped": "round_limit",
      "lines": [
        {
          "node": 4,
          "line": "raise:250,call",
          "pot": 500,
          "stack": 750,
          "reach": 0.08609911286370253,
          "values": "solved",
          "reason": null,
          "pack": "round-001.line-4.pack",
          "flops": 2,
          "sampling_error": null,
          "modeled_share": [
            0.0,
            0.0
          ],
          "next": null
        }
      ]
    }
  ],
  "strategy": "iteration/round-002.mean.json",
  "remaining_change": {
    "largest": 0.49999607645542826,
    "mean": 0.13990301709841277
  }
}
```

The example is the result of `docs/jobs/iteration.json`, with the second of
its two rounds and the one line of that round that has a pack.

| Field | Meaning |
|---|---|
| `kind` | `"iterate"`. |
| `name` | The name of the iteration. |
| `work` | The path of the directory, as it was given. |
| `complete` | `true` if the rounds stopped. `false` after a run that `--max-flops` or `--jobs-only` stopped. |
| `stopped` | Why the rounds stopped: `"target"`, `"sampling_error"`, `"round_limit"` or `"no_lines"`. `null` while the run is not complete. |
| `target`, `round_limit` | The settings of the iteration file. |
| `flops` | The number of flops, the number of flops of the set that they come from, how they were chosen (`"all"`, `"sample"` or `"list"`), and the seed of a sample. |
| `rounds[].round` | The number of the round, from 1. |
| `rounds[].preflop` | The preflop solve of the round: its iterations, whether it reached its target, and its exploitability in big blinds within the values of the round. |
| `rounds[].exploitability` | The exploitability of the mean of the preflop strategies of all rounds so far, within the values of the round, in big blinds: the mean of the two gains. |
| `rounds[].gains` | What the small blind and the big blind gain with a best response against that mean strategy, in big blinds. |
| `rounds[].change` | How far the ranges of the mean strategy moved since the round before, whose ranges the flops of the round were solved for: the largest difference of how often a hand class takes a line to the flop, and the mean over the lines, the seats and the 1,326 hands. `null` in the first round. |
| `rounds[].distance` | The same two numbers for how far the ranges of the preflop solution of the round are from the ranges that its flops were solved for. `null` in the first round. |
| `rounds[].sampling` | How far the exploitability moves when every value of a pack is moved by its standard error, in big blinds. `null` if a pack of the round has no sampling error that can be relied on: it holds every flop, its sample has fewer than 10 flops, or a class of it has no error. |
| `rounds[].stopped` | The reason in the round at which the rounds stopped, and `null` in every other round. |
| `lines[].node`, `line`, `pot`, `stack` | The node of the preflop tree at which the line reaches the flop, its actions, and its pot and stack in chips. |
| `lines[].reach` | The share of all deals in which both seats take the line with the mean strategy. |
| `lines[].values` | How the round valued the line: `"solved"`, `"partly_solved"` or `"modeled"`. |
| `lines[].reason` | Why the line is modeled. `null` for a line with a pack. |
| `lines[].pack` | The file of the pack whose values the round used, in the directory. |
| `lines[].flops` | The number of flops of that pack. |
| `lines[].sampling_error` | `null` without a pack, and for a pack that holds every flop of its set, such as a list. Otherwise an object: `largest`, the largest standard error of the value of a hand class, and `mean`, the mean over the classes, both in big blinds and both `null` if no error can be stated; `without_error`, the names of the classes of the player out of position and of the player in position that have a value and no error, because the sample shows no spread for them; and `small_sample`, `true` for a sample of fewer than 10 flops, whose errors are too small. |
| `lines[].modeled_share` | The share of the hands of the range of the player out of position and of the player in position, with the mean strategy, that the pack has no value for. 1 for a modeled line. |
| `lines[].next` | What the next round does with the line: `"solve"`, or the reason why it stays modeled. `null` in the round at which the rounds stopped. |
| `strategy` | The path of the mean strategy of the last round: the result. |
| `remaining_change` | The `change` of the last round: how far the ranges of the result are from the ranges that the flops of the last round were solved for. `null` after one round. |

The lines are in the order of the nodes of the preflop tree.

### Evaluate

```json
{
  "schema": 1,
  "kind": "evaluation",
  "pack": "packs/tiny.pack",
  "flop": "Ks7d4c",
  "hand": "QhQd",
  "line": [{ "action": "check", "amount": null }],
  "turn": null,
  "turn_line": null,
  "river": null,
  "river_line": null,
  "covered": true,
  "not_covered": null,
  "evaluation": {
    "node": 1,
    "player": "in_position",
    "pot": 100,
    "actions": [
      { "action": "check", "amount": null, "frequency": 0.9921875, "value": 0.5631932042936754 },
      { "action": "bet", "amount": 50, "frequency": 0.0078125, "value": -48.085601824139246 }
    ],
    "best": 0,
    "value": 0.18312449313404322,
    "selected": {
      "index": 1,
      "loss_chips": 48.64879502843292,
      "loss_big_blinds": 4.8648795028432925,
      "loss_pot_share": 0.48648795028432923
    },
    "translations": [],
    "approximate": false,
    "reference": {
      "kind": "stored",
      "job": "tiny",
      "solver_version": "0.1.0+results.3",
      "generated": "2026-12-23",
      "exploitability_share": 0.0010440236189766387,
      "re_solve_accuracy_share": null,
      "iterations": null,
      "converged": null
    }
  }
}
```

A spot that is not covered:

```json
{
  "schema": 1,
  "kind": "evaluation",
  "pack": "packs/tiny.pack",
  "flop": "Ks7d4c",
  "hand": "QhQd",
  "line": [{ "action": "check", "amount": null }, { "action": "bet", "amount": 40 }],
  "turn": null,
  "turn_line": null,
  "river": null,
  "river_line": null,
  "covered": false,
  "not_covered": {
    "reason": "line",
    "street": "flop",
    "place": 1,
    "text": "the action 2 of the line is not an action of the tree there"
  },
  "evaluation": null
}
```

| Field | Meaning |
|---|---|
| `flop`, `hand` | The cards as they were given. |
| `line` | The actions of the flop. It is the resolved line while the line is in the tree: every action is named as the tree names it, with its chips. From the first action that the tree does not have at its place, it holds the actions as they were written. So an action that was translated keeps its chips here. |
| `turn`, `turn_line`, `river`, `river_line` | The cards and the lines of the later streets. `null` for a street that was not given. A line is `null` also if the turn was not solved. If the line of the turn does not lead to the river, the line of the river is as it was given, and an action without chips has `null` for them. |
| `covered` | Whether the spot is covered. One of `not_covered` and `evaluation` is `null`. |
| `not_covered.reason` | `flop`, `line`, `after_the_flop`, `hand`, `selected`, `unsupported`, `unreached`, `unreached_by_one_player`, `ended` or `river`. See [the reasons](#spots-that-are-not-covered). A later version can add reasons. |
| `not_covered.street`, `.place` | For the reason `line`: the street of the line, and the place of the action in it, counted from 0. The place is the number of actions of the line if the line stops too early. `null` for other reasons. |
| `not_covered.text` | The reason as a sentence. |
| `evaluation.node`, `.player`, `.pot` | The node of the decision in the betting tree, who acts, and the chips in the pot. For a later street the node is that of the tree of the solve of the turn. |
| `evaluation.actions[]` | Every action of the decision with its frequency in the strategy and its value for the hand in chips. |
| `evaluation.best` | The index of the action with the highest value in `actions`, counted from 0. |
| `evaluation.value` | The value of the hand: the values of the actions weighted with their frequencies. |
| `evaluation.selected` | The index of the selected action and its loss in chips, in big blinds and as a share of the pot at the decision. `null` without `--select`. `loss_big_blinds` is `null` without `--big-blind`. |
| `evaluation.translations[]` | The sizes that were replaced: the place of the action in its line, or `null` for the selected action, the action as played and the action of the tree that was used. With lines on several streets the place counts through the lines of the turn and the river. |
| `evaluation.approximate` | `true` if a size was translated. |
| `evaluation.reference.kind` | `stored` for the solution of the pack, `safe_resolve` for a safe re-solve of the turn with the values of the pack, `live_solve` for a solve of the turn from ranges. A later version can add kinds. |
| `evaluation.reference.job`, `.solver_version`, `.generated` | The name of the job, the version of the solver that made the reference, and the date of the pack. |
| `evaluation.reference.exploitability_share` | The exploitability of the reference in the game that the frequencies and the values are of, as a share of the pot at the start of that game: the game of the flop for a stored solution, and the game from the ranges at the start of the turn for a solve of the turn of either kind. `null` if the manifest does not state it. A safe re-solve does not minimize this number: see [the numbers of a safe re-solve](#the-numbers-of-a-safe-re-solve). |
| `evaluation.reference.re_solve_accuracy_share` | For a safe re-solve: the larger exploitability of its two solves, each in its own game with the choice to take the stored value, as a share of the pot at the start of the turn. The target is compared with it. `null` for every other kind. |
| `evaluation.reference.iterations`, `.converged` | The iterations of a solve of the turn and whether it reached its target. For a safe re-solve they are those of the less accurate of its two solves. `null` for a stored solution. |

### Range

```json
{
  "schema": 1,
  "kind": "range",
  "pack": "packs/tiny.pack",
  "flop": "Ts9s2s",
  "line": [{ "action": "check", "amount": null }],
  "covered": true,
  "not_covered": null,
  "range": {
    "node": 1,
    "player": "in_position",
    "pot": 100,
    "actions": [{ "action": "check", "amount": null }, { "action": "bet", "amount": 50 }],
    "weight": 16.0,
    "summary": [
      {
        "action": "check",
        "amount": null,
        "frequency": 0.92041015625,
        "made": 0.8002652519893899,
        "draw": 0.0,
        "nothing": 0.19973474801061009
      },
      "..."
    ],
    "classes": [
      {
        "class": "AQs",
        "hands": 4,
        "weight": 4.0,
        "frequencies": [0.740234375, 0.259765625],
        "values": [28.84713813784303, 29.44220338935635]
      },
      "..."
    ],
    "hands": [
      {
        "hand": "QsQh",
        "weight": 1.0,
        "group": "made",
        "made": "overpair",
        "flush_draw": true,
        "straight_draw": null,
        "frequencies": [0.98046875, 0.01953125],
        "values": [33.676179620894494, 34.00928966425713]
      },
      "..."
    ]
  }
}
```

| Field | Meaning |
|---|---|
| `covered`, `not_covered` | As for `evaluate`. `range` is `null` for a decision that is not covered. |
| `range.weight` | The sum of the weights of the hands at the decision. |
| `range.summary[]` | For every action: how often the range takes it, and the shares of the groups `made`, `draw` and `nothing` among the hands that take it. The shares sum to one, or all are 0 if the range never takes the action. |
| `range.classes[]` | Every hand class with a hand in the range, with the number of its hands, the sum of their weights and the means of their frequencies and values. |
| `range.hands` | With `--hands`: every hand with its weight at the decision, its group and its numbers. `null` without `--hands`. |
| `hands[].made` | `nothing`, `low_pair`, `middle_pair`, `top_pair`, `overpair`, `two_pair`, `three_of_a_kind`, `straight`, `flush`, `full_house`, `four_of_a_kind` or `straight_flush`. |
| `hands[].flush_draw`, `.straight_draw` | Whether the hand has four cards of one suit, and its draw to a straight: `gutshot`, `open_ended` or `null`. |

### Report

```json
{
  "schema": 1,
  "kind": "decision_report",
  "pack": "packs/tiny.pack",
  "line": [{ "action": "check", "amount": null }],
  "covered": true,
  "not_covered": null,
  "report": {
    "node": 1,
    "player": "in_position",
    "pot": 100,
    "actions": [{ "action": "check", "amount": null }, { "action": "bet", "amount": 50 }],
    "total": {
      "flops": 3,
      "stands_for": 40,
      "weight": 640.0,
      "frequencies": [0.985009765625, 0.014990234375],
      "mean_value": 6.672859494604092
    },
    "by_type": [
      {
        "feature": "paired",
        "value": "yes",
        "flops": 1,
        "stands_for": 12,
        "weight": 192.0,
        "frequencies": [0.9921875, 0.0078125],
        "mean_value": 11.124518603602816
      },
      "..."
    ],
    "flops": [
      {
        "flop": "2c9cTc",
        "paired": false,
        "suits": "monotone",
        "connected": false,
        "high_card": "T",
        "flops": 1,
        "stands_for": 4,
        "weight": 64.0,
        "frequencies": [0.92041015625, 0.07958984375],
        "mean_value": 27.715817435539584
      },
      "..."
    ]
  }
}
```

The kind is `decision_report`. The kind `report` is that of the
[report of a pack](#the-report), which `generate` writes.

| Field | Meaning |
|---|---|
| `covered`, `not_covered` | As for `evaluate`. `report` is `null` for a decision that is not covered. |
| `flops`, `stands_for` of a row | The number of flops of the pack in the row, and the number of actual flops that they stand for. |
| `weight` | The sum of the weights of the hands at the decision, each times the number of flops that its flop stands for. |
| `frequencies`, `mean_value` | How often each action is taken, and the mean value of a hand in chips. `null` if no hand has a weight. |
| `report.by_type[]` | One row for every flop type that a flop of the pack has. `feature` is `paired`, `suits`, `connected` or `high_card`. `value` is `yes` or `no`, a suit pattern (`rainbow`, `two_tone`, `monotone`) or a rank. |
| `report.flops` | With `--flops`: every flop of the pack, in the order of its cards, with its type. `null` without `--flops`. |

### Sample

```json
{
  "schema": 1,
  "kind": "sample",
  "pack": "packs/tiny.pack",
  "seed": 7,
  "count": 1,
  "spots": [
    {
      "flop": "3c8d8h",
      "hand": "QsQh",
      "line": [{ "action": "check", "amount": null }],
      "node": 1,
      "player": "in_position",
      "gap": 0.2543143653573477,
      "arguments": "--flop 3c8d8h --hand QsQh --line check"
    }
  ]
}
```

| Field | Meaning |
|---|---|
| `seed`, `count` | The seed, and the number of spots that were asked for. |
| `spots[]` | The spots that were drawn, in the order of the draws. There can be fewer than `count`. |
| `spots[].flop`, `.hand`, `.line` | The flop as the pack holds it, the hand, and the actions that lead to the decision. |
| `spots[].node`, `.player` | The node of the decision in the betting tree, and who acts. |
| `spots[].gap` | The gap between the values of the two best actions for the hand, as a share of the pot at the decision. `null` for a decision with one action. |
| `spots[].arguments` | The spot as arguments of `evaluate`. |

### Bench

```json
{
  "schema": 1,
  "kind": "bench",
  "version": "0.1.0",
  "quick": true,
  "threads": 2,
  "memory_limit": 1073741824,
  "machine": { "processor": "Intel(R) N95", "logical_processors": 4, "memory_bytes": 15960150016 },
  "subgames": [
    {
      "case": "river",
      "board": "Ks7d4c3h2s",
      "tree": "default: two bet sizes, two raise sizes, all-in, three raises",
      "nodes": 207,
      "pot": 550,
      "stack": 9750,
      "hands": { "out_of_position": 422, "in_position": 511 },
      "weights": { "out_of_position": 422.0, "in_position": 511.0 },
      "memory_bytes": 768792,
      "skipped": null,
      "seconds_per_iteration": null,
      "seconds_per_check": null,
      "solve": {
        "target": 0.003,
        "iterations": 300,
        "converged": true,
        "exploitability_share": 0.00293,
        "seconds": 0.38,
        "seconds_per_iteration": 0.00127
      },
      "peak_memory_bytes": 7221248
    }
  ],
  "lookup": {
    "pack_bytes": 3412368,
    "flops": 60,
    "blocks": 480,
    "lookups": 2000,
    "open_microseconds": 189.6,
    "frequencies_microseconds": 39.4,
    "values_microseconds": 50.3
  }
}
```

The example is the result of
`reisko bench --quick --threads 2 --case river --case lookup --pretty` on
the same day and machine. Its numbers are shortened, and the objects of the
machine, the hands and the weights are written on one line each.

| Field | Meaning |
|---|---|
| `version` | The version of the tool. |
| `quick`, `threads`, `memory_limit` | The arguments of the run. |
| `machine.processor`, `machine.memory_bytes` | The name of the processor and the memory of the machine. `null` where the system does not say. |
| `machine.logical_processors` | The number of logical processors that the process can use. A core with two threads counts as two. |
| `subgames[]` | The subgames that were asked for, in the order of the table of cases of [`reisko bench`](#reisko-bench): the reference game first. |
| `subgames[].case` | The name of the case: `reference-river`, `reference-turn`, `reference-flop`, `reference-flop-no-raises`, `river`, `turn` or `flop`. |
| `subgames[].board`, `tree`, `nodes` | The subgame: its board, its betting tree in words and the nodes of the tree. |
| `subgames[].pot`, `stack` | The pot at the start of the subgame and the chips that each player has behind. |
| `subgames[].hands` | The hands of each player on the board. |
| `subgames[].weights` | The sum of the weights of the hands of each player. A hand that the player always holds has the weight 1, so the sum equals the number of hands unless the ranges are weighted, as in `reference-turn`. |
| `subgames[].memory_bytes` | The memory of the stored values of a solve. |
| `subgames[].skipped` | Why the subgame was not run. `null` if it was. |
| `subgames[].seconds_per_iteration`, `seconds_per_check` | The time of one iteration and of one check of the exploitability, from two timed iterations. `null` if the subgame was solved to the target or not run. |
| `subgames[].solve` | The solve to the target: the target of `--target`, the iterations, whether the target was reached, the exploitability, the time, and the time per iteration with the checks. `null` if the subgame was only timed or not run. |
| `subgames[].peak_memory_bytes` | The largest memory that the process held up to the end of the case. `null` where the system does not say, and for a subgame that was not run. |
| `lookup` | The lookups in a pack: the size of the pack, its flops and blocks, the number of lookups of each kind, the time to open the pack, and the mean time of a lookup of frequencies and of values, in microseconds. `null` if the case was not asked for. |
