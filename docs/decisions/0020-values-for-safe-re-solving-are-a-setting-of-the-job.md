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
- A value is one that a hand can have: finite, and from 0 to the pot and
  both stacks of the job. A hand can check and fold from the start of the
  turn on, so its best response value is not below 0. `verify` checks this
  for every block, and a live solve checks every value that it reads. A
  value outside is an error that names the pack as damaged.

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
- A safe re-solve states two numbers, each under its own name. The
  accuracy of the re-solve is the larger exploitability of its two solves,
  each in its own game with the choice to end the hand. The target is
  compared with it. The exploitability is that of the two strategies
  against each other in the game from the ranges, which the frequencies
  and the values of an answer are of. A safe re-solve does not minimize
  the second number. Its two strategies are safe, and they need not be
  best responses to each other, so the actions that a hand mixes can
  differ in value.
- If the stored strategy takes a line of the flop with one player and
  never with the other, the turn is not covered, and the reason says that
  the pack holds the values. A re-solve of the player who takes the line
  alone needs that player's range and the stored values of the other. It
  is not built yet.
- A pack whose job states the values and that lacks the block of a line is
  damaged. A live solve fails with an error that says so, and it does not
  fall back to a solve from ranges.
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

### The guarantee and its slack

Played after the stored strategy of the flop, the re-solved strategy of a
player gives the other player what the stored solution gave, and a slack on
top.

In the game of a re-solve the other player can end the hand with every hand
for its stored value, and the stored strategy of the re-solved player holds
every hand to exactly that value. So an exact solution of that game gives
the other player the stored values and no more. A solve stops at an
exploitability above zero, which is the mean of the gains of both players,
so the other player gains at most twice that. A solve that reached its
target has an exploitability of at most the target times the pot at the
start of the turn. The stored numbers add their error. On a turn that is
reached, the other player therefore wins more than against the stored
solution by at most:

- twice the target of the re-solve times the pot of the turn. With the
  default target of 0.3 percent this is 0.6 percent of the pot of the
  turn;
- half a step of the precision of a value over the range of the values of
  its block, and the error of the stored frequencies.

In the whole game of a flop each turn counts with the probability that it
is reached. The lines of the flop exclude each other, and so do the turn
cards after a line, so these probabilities sum to at most one. The slacks
of all turns of all lines then add up to at most the largest of them:
twice the target times the largest pot at the start of a turn.

The slack is not small at the default target. Measured on one job, with an
exact best response in the whole game of the flop: the ranges `QQ, AJs,
98s` and `TT, AQs` on `Ks7s4s`, a pot of 100, stacks of 150 and one bet of
three quarters of the pot on every street. All 147 turns of its three
lines were replaced, for one player at a time. The numbers are what the
other player wins more than against the stored solution, in chips, against
the re-solved player out of position and in position. A negative number
is a strategy that is less exploitable than the stored one.

| Stored solution of the flop | Target of the solves of the turn | Safe re-solve | Solve from ranges |
|---|---|---|---|
| 40 iterations, exploitability 1.18 chips | 0.3 percent | +0.302 and +0.186 | -0.138 and -0.551 |
| 40 iterations, exploitability 1.18 chips | 0.002 percent | -0.145 and -0.088 | -0.478 and -0.559 |
| Default target of a job, exploitability 0.23 chips | 0.3 percent | +0.573 and +0.329 | +0.228 and +0.131 |
| Default target of a job, exploitability 0.23 chips | 0.002 percent | -0.003 and -0.009 | -0.107 and +0.124 |

What the numbers say:

- At the default target of 0.3 percent the safe re-solve was more
  exploitable than the stored solution in all four cases, within its slack
  of 1.5 chips. The solve from ranges did better than the safe re-solve in
  all four.
- At a target of 0.002 percent the safe re-solve was never more exploitable
  than the stored solution. The solve from ranges did better in three of
  the four cases. In the fourth it lost 0.124 chips to the stored solution,
  and nothing bounds such a loss.
- So on this job the safe re-solve was the less exploitable one in one case
  of eight. It is the one with a bound, and the bound is as wide as its
  slack. At the default target the slack of 0.6 to 1.5 chips is larger
  than the exploitability of both stored solutions.

The numbers do not depend on the machine. The test
`the_change_over_all_turns_is_as_recorded` of the crate `reisko-study`
pins them.

### Measured cost

The values of one line to the turn take 230,552 bytes of a pack with 16
bits: a block of 230,520 bytes, which is a header of 24 bytes and 98
numbers of 2 bytes for each of 1,176 hands, and its entry of 32 bytes in
the index. A flop of a job with three lines to the turn takes 691,656
bytes. Two jobs with three lines were measured:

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
- Good: the guarantee and its slack are tested with an exact best response
  in the whole game of a flop, against the stored strategy of the flop.
- Bad: at the default target a safe re-solve can be more exploitable than
  the stored solution, and than a solve from ranges. The guarantee needs a
  tighter target than the default to be worth its cost.
- Bad: a line that one player never takes has no safe re-solve yet.
- Bad: the default library has no bound on the exploitability of its live
  solves.
- Bad: a library with the values is ten times larger and more. A later
  format version can store the turn cards after suit isomorphism and the
  hands of the ranges only.
- Bad: a safe re-solve is two solves and holds three games in memory. It
  needs more than three times the memory of a solve from ranges.
