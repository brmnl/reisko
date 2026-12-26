---
status: proposed
date: 2026-12-26
---

# Flops of three or more players are valued by sampled showdown equities

## Context and problem statement

The preflop solver values a line that reaches the flop with a source of
position values. The source that ships is the equity model of
`reisko-values`: every hand class gets the share of the pot that it wins at
a showdown against the ranges of the other players. For two players this
share is exact.

For three or more players the model multiplied, for each class, its
equities against each of the other ranges and raised the products to one
power, so that the shares summed to the pot. A hand that beats one opponent
is more likely to beat the next, and the product does not know that. With
all hands in every range it overstated strong hands and understated weak
ones ([issue 165](https://github.com/brmnl/reisko/issues/165)):

| Players | Aces, product | Aces, sampled | 32o, product | 32o, sampled |
|---|---|---|---|---|
| 4 | 0.719 | 0.636 | 0.097 | 0.142 |
| 6 | 0.648 | 0.495 | 0.047 | 0.092 |
| 9 | 0.581 | 0.350 | 0.022 | 0.059 |

The maintainer decided to replace the product by sampled showdown equities
between hand classes for three or more players, computed for an edge from
its ranges. This record fixes how they are sampled, with how many deals,
and what the change does to stored results.

### How the values enter a solve

The multiway solver asks the source once for every flop of the tree in
every iteration, and once more in every check of the gains, which comes
every ten iterations. It asks with the ranges that the strategy of the
moment brings to the flop, pot by pot if the stacks are unequal. It needs a
value for all 169 classes of every player: regret minimization also asks
what a hand that never takes a line would win on it.

A tree of three players at 100 big blinds has 28 flops, a tree of six
players at 20 big blinds has 765, and a tree of nine players at 15 big
blinds has 6,180. So a solve asks thousands to millions of times, and the
answer for an edge has to take about a millisecond, as the product did.

## Considered options

For where the sample lives:

- In the solver: value a flop of three or more players with the boards of
  the deals that the solver already has, as it values a showdown after an
  all-in. This needs no second sample. The values would then not come from the
  source, which decision record 0005 makes the one way to value an edge,
  and a source could no longer value such a flop in another way.
- In the model, behind the interface, with a sample of its own.

For the sample of the model:

- A fixed list of deals for every number of players, each deal weighted
  with the product of the weights of its hands in the ranges. It costs as
  much as the product did. With narrow ranges almost no deal has a weight:
  three players with a twentieth of the hands each are all in their ranges
  in one deal of 8,000, which is 6 of 50,000 deals.
- Deals drawn from the ranges of all players, and a class valued by the
  deals in which its player holds it. A class outside the range of its
  player then has no value, and the solver needs one.
- For each player, deals of the others drawn from their ranges, and in
  every deal one hand for each of the 169 classes of the player.

For the boards of the deals:

- A new board for every deal. Every hand of every deal then needs an
  evaluation of seven cards: 170 or more for a deal.
- A fixed list of boards with the strength of every hand on every board in
  a table. A deal then needs 170 lookups and no evaluation. The list is a
  sample too and sets a floor for the error.

For the sum of the shares:

- Scale the shares of an edge with one factor, so that the players get the
  whole pot on average, as the product model did.
- Leave the shares as they are sampled.

## Decision outcome

The model samples, behind the interface, for each player of an edge with
three or more players.

- **The deals.** For each player the model deals a number of times, 1,000
  by default: a hand to each of the others, drawn from the range of that
  player by its weights, and a board. If two hands share a card, the deal
  is drawn again as a whole, so a set of hands comes as often as the
  product of its weights says, with card removal between the others. After
  128 such draws a deal is left out.
- **The boards.** A board is drawn from a fixed list of 4,096 boards until
  it shares no card with the hands. The list is drawn once with a seed of
  its own. A table of 17 MB holds the strength of every hand on every
  board, and the first edge of three or more players in a process builds
  it.
- **The hands of the player.** In every deal each class gets one of its
  hands. One of twelve ways to choose gives every class a hand, and twelve
  is the smallest number that the 4, 6 and 12 hands of a class divide, so
  every hand of a class is as likely as the others. A hand that shares a
  card with the deal does not count. So a class counts in a deal as often
  as its hands fit the deal, which is card removal between the player and
  the others.
- **The count.** A hand wins the pot, an equal part of it in a tie, or
  nothing. The pot is counted in 2,520 parts, which 1 to 9 winners all
  divide, so the sums are whole numbers.
- **The numbers.** The generator is `SplitMix64`. Every deal has its own
  sequence, made from the seed and the number of the deal. A small change
  of a range then changes few deals and leaves the others as they are, so
  the values of a flop do not jump from one iteration to the next. All
  players of an edge are sampled with the same sequences.
- **No factor.** The shares stay as they are sampled. They sum to the pot
  only within the sampling error, and "The sum of the shares" below
  states its size. A factor would need the chance of every class of a
  player in a deal of all players, which the model does not sample, and
  the factor of the product model took the chance from the range of the
  player alone.

The values of a player depend on the ranges of the others only. The same
edge and settings give the same bits on every machine and on every thread:
the sample uses whole numbers, and floating-point numbers only in
additions, multiplications, divisions and comparisons (decision record
0015). The power function that the product needed, written without the
functions of the platform, is removed with the product. The last
consequence of decision record 0015 names that function, and it no longer
applies.

The product is not kept as a setting. Nothing in the project uses it any
more.

### The number of deals

The error of a share falls with the square root of the number of deals,
and the time for an edge grows in proportion to it. With all hands in every
range, against the equity calculation of `reisko-eval` with 100,000 deals
per class: the mean and the largest distance of a share over the 169
classes of a player and the seeds 0 to 7.

| Deals per player | 3 players | 6 players | 9 players |
|---|---|---|---|
| 250 | 0.0278 and 0.121 | 0.0268 and 0.112 | 0.0264 and 0.127 |
| 500 | 0.0189 and 0.087 | 0.0200 and 0.098 | 0.0201 and 0.101 |
| 1,000 | 0.0141 and 0.062 | 0.0133 and 0.059 | 0.0135 and 0.069 |
| 2,000 | 0.0098 and 0.040 | 0.0098 and 0.046 | 0.0100 and 0.046 |
| 4,000 | 0.0073 and 0.028 | 0.0073 and 0.034 | 0.0072 and 0.031 |
| 16,000 | 0.0051 and 0.029 | 0.0045 and 0.021 | 0.0043 and 0.020 |
| 256,000, seed 0 only | 0.0041 and 0.015 | 0.0032 and 0.012 | 0.0027 and 0.010 |

The last row is the floor that the fixed list of boards sets, for ranges
with all hands. The ignored test
`the_error_of_every_class_is_as_the_documentation_says` of `reisko-values`
computes every row of the table.

The table of the issue with the new model, with its default settings,
and a reference of 200,000 deals:

| Players | Aces, product | Aces, sample | Aces, reference | 32o, product | 32o, sample | 32o, reference |
|---|---|---|---|---|---|---|
| 4 | 0.719 | 0.636 | 0.635 | 0.097 | 0.152 | 0.140 |
| 6 | 0.648 | 0.468 | 0.491 | 0.047 | 0.096 | 0.089 |
| 9 | 0.581 | 0.332 | 0.347 | 0.022 | 0.050 | 0.062 |

The largest distance from the reference in this table was 0.234 with the
product and is 0.023 with the sample.

What the error does to a solution was measured on three players at 100
big blinds with the default options: 50,000 deals of the solver and 300
iterations. The measure is the mean distance of the frequencies of the
first decision between two solutions.

| Changed between the two solutions | Mean distance |
|---|---|
| The seed of the model, 500 deals per player | 0.021 to 0.025 |
| The seed of the model, 1,000 deals | 0.009 to 0.012 |
| The seed of the model, 2,000 deals | 0.005 to 0.011 |
| The seed of the model, 4,000 deals | 0.005 to 0.006 |
| The seed of the model, 16,000 deals | 0.004 to 0.005 |
| The seed of the 50,000 deals of the solver, with 1,000 deals of the model | 0.021 to 0.030 |

Each row compares three solutions, so it has three distances. With 1,000
deals the sample of the model moves the solution less than half as much as
the sample of the solver does. With 500 deals it moves it nearly as much.
More than 1,000 deals bring little while the solver has 50,000 deals, and
they cost time in proportion. The default is 1,000.
`EquityModel::with_samples` takes another number, up to 1,000,000.

The table was measured once, on 2026-12-26 on the Intel N95 of the
benchmarks, with a program that is not in the repository and that calls
`solve_multiway`. Nothing in the tree repeats the rows of 500, 2,000, 4,000
and 16,000 deals. The ignored test
`the_seed_of_the_model_moves_a_solution_less_than_the_seed_of_the_deals`
of `reisko-preflop` repeats the comparison for 1,000 deals: it holds the
model below 0.015 and below half of the solver.

### The size of a sample

The share of a class is a mean over the deals in which its hand shares no
card with the deal. A share `s` from `n` such deals has a standard error
of the square root of `s * (1 - s) / n`. So the error of a share depends
on `n` and not on the number of deals, and `n` depends on the ranges.

- **Ranges that leave the class free.** With all hands for the others, a
  class counts in 68 percent of the deals with three players, in 50
  percent with six and in 35 percent with nine: the part of the 1,326
  hands that avoid the 9, 15 or 21 cards of a deal. With 1,000 deals the
  standard error of a share is then at most 0.019, 0.022 and 0.027.
- **Ranges that hold the cards of the class.** The class counts in fewer
  deals, and its error is larger than these bounds. Three players, the
  two others with ace-king suited: kings and aces count in 13 percent of
  the deals, 128 and 127 of 1,000 with the seed 0. Over the seeds 0 to 15
  the share of the kings was up to 0.132 from a reference of 200,000
  deals, and the share of the aces up to 0.073. Two others with aces or
  kings: ace-king suited and aces count in 17 percent of the deals, and
  were up to 0.068 and 0.057 from the reference. Nine players, the others
  with a fifth of the hands: aces and ace-king suited count in 13 percent
  of the deals, 126 and 136 of 1,000.
- **The list of boards.** With 200,000 deals in the same cases the kings
  were still 0.017 from the reference and the aces 0.018. Against few
  hands of the others, the fixed list of boards leaves more than the floor
  of the table above, which is for all hands.
- **Deals that are left out.** A deal whose hands still share a card after
  128 draws is left out. That does not move the shares: a deal is kept
  when one of its draws fits, and the hands of that draw come as often as
  before. But it makes the sample smaller without a sign. It happens with
  many players whose ranges are narrow and share hands. If every deal is
  left out, every class has the value 0.

Of 10,000 deals with the seed 0 and the same range for each of the others:

| Range of each of the others | Players | Deals left out |
|---|---|---|
| A fifth of the hands, 290 hands | 7 or fewer, 8, 9 | 0, 2, 295 |
| 99+, ATs+, AKo, AQo, 76 hands | 6 or fewer, 7, 8, 9 | 0, 253, 4,863, 9,027 |
| QQ+, AKs, AKo, 34 hands | 4 or fewer, 5, 6, 7, 8 | 0, 2, 5,216, 9,836, 10,000 |

The tests of `reisko-values` pin these numbers:
`a_class_counts_in_the_deals_that_leave_its_hand_free`,
`deals_of_many_players_with_narrow_ranges_are_left_out` and
`a_class_that_the_others_block_has_a_larger_error`.

The model does not tell a caller how many deals a share rests on or how
many deals were left out. A solver would need these numbers next to the
values, in `EdgeValues`, and that changes the interface of decision record
0005. It is left open.

### The sum of the shares

The players of an edge are sampled one by one, so their shares sum to the
pot only within the sampling error. With all hands in every range, 1,000
deals and the seeds 0 to 15, what the players are paid on average, less
the pot, as a share of the pot:

| Players | Root mean square | Largest |
|---|---|---|
| 3 | 0.0268 | 0.0577 |
| 4 | 0.0230 | 0.0431 |
| 6 | 0.0242 | 0.0499 |
| 9 | 0.0294 | 0.0770 |

The mean over the seeds is zero within the noise. All players of an edge
are sampled with the same sequences, so with equal ranges they get the
same values, and the error of one player is the error of all. With a seed
of its own for every player the root mean square was 0.0145 for three
players and 0.0111 for six, about half. The test
`the_shares_of_an_edge_sum_to_the_pot_within_the_documented_error` of
`reisko-values` computes these numbers.

A sequence of its own for every player would halve this error. It would
also end the equal values of players with equal ranges, and it changes
every sampled value. It is left open.

### What it costs

Measured on 2026-12-26 on the Intel N95 of the benchmarks while the
machine ran other work. The
[benchmarks](../BENCHMARKS.md#the-equity-model-for-three-or-more-players)
have the commands and the load averages.

- **One edge.** Measured once with a program that is not in the
  repository. The product is not in the tree any more, so the tree cannot
  repeat it. Both models were held in one process and called in turn.
  By the least of 30 times, an edge of three to six players takes 0.7 to
  2.5 ms. That is 1.1 to 1.9 times as long as with the product for ranges
  with all hands, and 2.6 to 4.9 times as long for ranges with a fifth of
  the hands, where the product was cheap. An edge of nine players takes
  12 to 23 ms, which is 6 to 28 times as long, because eight hands from
  the ranges often share a card and are dealt again.
- **The table.** The first edge of three or more players in a process
  builds the table of the boards in 0.4 to 0.6 s.
- **A solve with the default 50,000 deals.** Three players at 100 big
  blinds: an iteration took 27 ms of CPU and takes 33 ms. Six players at
  20 big blinds: 300 iterations took 314 s of CPU and take 490 s, a factor
  of 1.56.
  Six players at 100 big blinds: 100 iterations took 896 s of CPU and take
  1,213 s, a factor of 1.35. Nine players at 15 big blinds with 10,000
  deals: 30 iterations took 356 s of CPU and take 510 s, a factor of 1.43.
- **A solve with few deals.** The cost of the model does not fall with the
  deals of the solver. The benchmark of six players with 500 deals took
  5.1 s and takes 20.2 s.
- **The tests.** Measured once, with `cargo test` on the model before and
  after, under a load average of 14 to 20: the tests of `reisko-preflop`
  that solve trees of three or more players took 23 s and take 35 to 40 s.
  The tests of `solve preflop` in `reisko-cli` took 4 s and take 9 to 12 s.

The cost could be lowered where it buys nothing: a flop that few deals of
the solver reach needs fewer deals of the model. The solver would have to
tell the source how many of its deals reach an edge, which changes the
interface of decision record 0005. This is not done here.

### What changes in a solution

Two solves with the default options, before and after:
`reisko solve preflop --players 3 --stack 10000` and
`reisko solve preflop --players 6 --stack 2000 --threads 4`. The shares are
shares of all 1,326 hands.

| | 3 players, 100 big blinds, before | after | 6 players, 20 big blinds, before | after |
|---|---|---|---|---|
| Iterations | 270, target reached | 300, the limit | 300, the limit | 300, the limit |
| Largest gain of a seat, in big blinds | 0.0098 | 0.0124 | 0.0285 | 0.0305 |
| The first seat raises | 34.1 percent | 34.5 percent | 11.5 percent | 11.1 percent |
| Hands that change their action at the first decision | | 1.7 percent | | 1.2 percent |
| The small blind calls a raise of the button | 31.7 percent | 32.3 percent | 20.7 percent | 21.5 percent |
| The big blind folds to a raise of the button and a call of the small blind | 45.5 percent | 3.0 percent | 49.4 percent | 4.8 percent |
| The big blind calls there | 45.0 percent | 87.6 percent | 35.8 percent | 79.9 percent |

- The first decisions move little.
- The largest change is where a player closes the betting of a pot of
  three. The big blind folded half of its hands there and now folds 3 to 5
  percent of them. The product gave a weak hand far less than its showdown
  equity, and the sample gives it all of it: three-two offsuit calls 35
  percent of the time with three players, where it folded always. The call
  costs 150 chips for a pot of 750, so a fifth of the pot is enough. A
  showdown model lets a weak hand see all five cards for that price. Real
  play does not, and this is the error of the model that stays.
- Suited connectors enter a pot of three more often and small pairs less
  often: with three players the small blind calls the raise with
  seven-six suited 96 percent of the time, from 0, and with twos 61
  percent of the time, from 99.
- The solve of three players needs more iterations. The default command,
  `reisko solve preflop --players 3 --stack 10000`, reached its target of
  0.01 big blinds after 270 iterations before. It now ends after its 300
  iterations with "target of 0.01 big blinds missed" and a largest gain of
  1.236 chips, which is 0.0124 big blinds. With `--max-iterations 1000` it
  reaches the target after 570 iterations. The default limit is not
  changed here. More deals of the model do not change that: in the
  measurement of the seeds above, which nothing in the tree repeats, the
  largest gain after 300 iterations was 0.010 to 0.012 big blinds for
  three seeds with 16,000 deals per player.
- Six players at 100 big blinds do not come closer to their target. The
  largest gain of a seat after 100 iterations was 0.127 big blinds and is
  0.135.

### Stored results

No stored data depends on the values of a flop of three or more players.

- Packs and work directories hold postflop solutions of two players. Their
  stamp is the version of the solver with `RESULTS_REVISION` of
  `reisko-postflop`, and it stays as it is: no result of the postflop
  solver changes.
- `reisko iterate` solves trees of two players only, and its files hold
  solutions of two players. The values of a flop of two players are the
  same bits as before, so a directory of an iteration that was started
  before this change goes on with the same numbers.
- `solve preflop` writes its result to the terminal. A result of three or
  more players changes, and a result that was saved before cannot be told
  from a new one by a field: the result has no version of the solver. The
  change is named in the changelog as a change of results.
- One snapshot pinned values of the model for three players, the bits of
  four values in the tests of `reisko-values`. It is renewed. The snapshot
  of `solve preflop` in the tests of the command is of two players and
  stays as it is.

### Consequences

- Good: the values of a flop of three or more players are showdown
  equities with card removal, up to a stated sampling error, for every
  class and every range.
- Good: no power function and no iteration for a power in the model.
- Bad: an edge of three to six players takes 1.1 to 4.9 times as long as
  before, and an edge of nine players more. A process that values such an
  edge builds a table of 17 MB first. A solve of six players at 20 big
  blinds takes 1.56 times the CPU time.
- Bad: the values have a sampling error, and the shares of an edge sum to
  the pot only within it: 0.023 to 0.029 of the pot in root mean square
  with all hands.
- Bad: the error of a share depends on the ranges. A class whose cards the
  others hold, and any class against many players with narrow ranges,
  rests on far fewer deals than 1,000, and a caller cannot see how many.
- Bad: the solve of three players at 100 big blinds with the default
  options no longer reaches its target within the default limit of 300
  iterations and ends with "target missed". It needs 570. The limit is not
  changed here.
- Open: a count of the deals behind a share for the caller, and a sequence
  of its own for every player.
- Bad: the list of boards is fixed. More than about 16,000 deals per
  player gain little.
- Bad: the model still knows nothing of the betting after the flop. This
  change removes the error of the product, not the error of a showdown
  model.
