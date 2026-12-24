---
status: accepted
date: 2026-12-24
---

# The values for safe re-solving are a setting of the job, off by default

## Context and problem statement

Record 0011 states the method of a safe re-solve of the turn, the data that
it needs and what the data costs. It decided that a pack can hold the values
as a block kind of its own and that the job decides whether to write them.
It left the default of that setting open, because the PRD asked both for
the guarantee of a safe re-solve and for a library of a few GB.

Without the values a live solve of the turn starts from the ranges that the
stored strategy brings to the turn, and from nothing else. Its strategy can
be exploited by a player who plays the flop in another way than the ranges
assume, and nothing bounds by how much.

The questions are the default of the setting, the form of the data in a
pack, and what a live solve says about itself.

## Considered options

- Store the values in every pack.
- Never store them, and state every live solve as a solve from ranges.
- Make the values a setting of the job that is off by default, state in
  the manifest whether a pack carries them, and let every live answer state
  its kind.

## Decision outcome

Chosen option: the values are a setting of the job, off by default.

### The setting and the manifest

- A job file has the field `pack.turn_values`, a truth value with the
  default `false`. The values are stored with the bits of
  `pack.value_bits`.
- The manifest of a pack holds its job with every default filled in, so
  every pack states whether it carries the values. `inspect` and `coverage`
  show it, and `estimate` states the size of a pack with and without them.
- Two packs that differ only in this setting are of the same situation.
  Their decisions are the same bytes.

### The data

- The values are blocks of kind 3. A pack with the values has one block
  for every flop and every line of the flop that leads to the turn. The
  node of its key is the node at which the turn card is dealt.
- A block is a block of values with 98 numbers for each of the 1,176 hands
  of the flop: for the player out of position and then for the player in
  position, one value for each of the 49 turn cards in the order of the
  cards. A hand outside the range of a player and a hand that holds the
  turn card have the value 0.
- A value is the best response value of the hand at the start of the turn
  against the stored strategy of the other player, in chips, with the chips
  that the player put in on the flop counted back in. This is what the
  method of record 0011 gives a hand for ending the game.
- A block has 230,520 bytes with 16 bits and 115,272 bytes with 8 bits,
  for every job. This is below the limit of 1 MiB of record 0016, and below
  the largest block of values that the format allows, which has 255 numbers
  for a hand.
- `verify` checks the blocks like the blocks of the decisions: their number
  and shape, and for the flops that it solves again every value within the
  error of its quantization.

### The live solve

- A live solve of the turn is a safe re-solve if the pack holds the values,
  and a solve from ranges if not. A caller can ask for a solve from ranges
  also when the values are there.
- Every answer states its kind: the reference of an evaluation, a range
  view, a choice of the strategy player, and the result of `evaluate` as
  text and as JSON. The kinds are a safe re-solve, a solve from ranges and
  a solve with locks.
- The method gives the strategy of one player at a time. A safe re-solve
  is two solves, one for each player, in each of which the other player
  holds every hand of the range of the job and may end the hand for its
  stored value. The two strategies are then put into the game from the
  ranges, and the numbers of an answer are those of the two strategies
  played against each other.
- The stated exploitability of a safe re-solve is that of the less
  accurate of its two solves, in its game with the choice to end the hand.
  It says how accurate the re-solve is.
- A solve with locks stays a solve from ranges. A lock declares a strategy
  that is not that of the stored solution. The stored values say what a
  hand is worth against the stored solution, so they do not bound anything
  against the declared strategy.
- The values are renamed with the hands for the canonical order of the
  suits of record 0018, and they decide between renamings that keep the
  board and the ranges.

### Versions

The format numbers stay 1, as record 0019 allows before the first release.
This record adds to the changes that record 0019 covers:

- Job files have the field `pack.turn_values`. A version without the field
  refuses a job file and a pack that state it, with the message for an
  unknown field, which names the field. Every pack of this version states
  it, because the manifest holds the job with every default.
- Packs can hold blocks of kind 3. A reader that does not know the kind
  skips its blocks, as record 0010 says for every kind that a reader does
  not know, and its lookups of decisions give the same numbers.

### Measured cost

The values of a flop take 691,656 bytes for every line to the turn, with
16 bits and with their entries in the index. Two jobs were measured:

| Job | Flops | Lines to the turn | Pack without the values | Pack with the values | Values against decisions |
|---|---|---|---|---|---|
| Three flops, one bet size on the flop, 8 and 16 bits | 3 | 3 | 87,329 bytes | 2,162,296 bytes | 24.2 times |
| Four flops, one bet size on every street, 16 bits | 4 | 3 | 267,310 bytes | 3,033,933 bytes | 10.4 times |

Record 0011 measured seven to nine times. Two things make the factor
larger here. Version 1 of the pack format stores all 49 turn cards, and
record 0011 counted the 36.0 turn cards that a flop has on average after
suit isomorphism, which is a factor of 1.36. And the factor depends on the
tree: it is the lines to the turn against the actions of the decisions of
the flop. The first job has few actions for its lines, and it stores its
frequencies with 8 bits. The second job has the factor 7.7 with 36 turn
cards, which is within the range of record 0011.

### Consequences

- Good: a library of a few GB stays possible, and a library that needs the
  guarantee can have it for the stated cost.
- Good: no answer of a live solve claims a guarantee that it does not
  have. A pack and an answer both say what they are.
- Good: the guarantee is tested with an exact best response in the whole
  game of a flop, against the stored strategy of the flop.
- Bad: the default library has no bound on the exploitability of its live
  solves.
- Bad: a library with the values is ten times larger and more. A later
  format version can store the turn cards after suit isomorphism and the
  hands of the ranges only.
- Bad: a safe re-solve is two solves and holds three games in memory. It
  needs more than three times the memory of a solve from ranges.
