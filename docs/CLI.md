# Command-line tool

The crate `reisko-cli` builds the command `reisko`. This page describes its
commands, its exit status and the format of its results.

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
| 1 | The spot cannot be solved as given, or the result could not be written. The message starts with `error:` and has one line. |
| 2 | The command line is invalid: an unknown or missing argument, or a value that cannot be read. The message names the argument. |

The same arguments give the same output on every run. The command reads no
clock and no file. Its only randomness is the seeded sample of deals of a
push/fold game of three or more players.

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

## Result format

Every result is one JSON object. Its first field is `schema`, the version of
the format. This page describes version 1.

- The number rises when a field is removed or renamed, or when its meaning
  changes. A new field can be added without a new number, so a reader should
  ignore fields that it does not know.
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
