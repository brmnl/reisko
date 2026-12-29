---
status: accepted
date: 2026-12-26
---

# Flops of a game of three or more players are valued along a line through the equal share

## Context and problem statement

Since decision record 0027 the equity model gives every hand class of a
flop of three or more players its sampled showdown share. A hand gets its
whole share, as if it saw five cards for the price of a call. Three players
at 100 big blinds with the default options: after a raise of the button and
a call of the small blind, the big blind folded 3.0 percent of its hands.
Six players at 20 big blinds: 4.8 percent
([issue 216](https://github.com/brmnl/reisko/issues/216)).

A flop of two players inside such a game had the same defect. It was
valued with exact equities: with three players the big blind folded 0.0
percent of its hands to a raise of the button after a fold of the small
blind.

The project has no solver for three or more players after the flop, and
the PRD excludes one. So an adjustment is a model, and it can be fitted to
solutions of two players only.

The maintainer decided the frame after a proposal with measured data:

- The form is a line in the showdown share through the equal share of the
  pot, with a slope of 0.5.
- A position shift of 0.05 of the pot moves value from the first seat to
  the last.
- Both fade with a short stack behind.
- Every flop of a game of three or more players is valued this way, also a
  flop of two players inside such a game. A plain solve of two players
  keeps every bit. It has an issue of its own, issue 218.

This record fixes what the frame left open: where a source of values
learns the game of an edge, how the line meets the position edge of two
players, what the command states, and what was measured.

### What solved flops of two players say

Measured once, on 2026-12-26 on the Intel N95 of the benchmarks, with
programs that are not in the repository. The tree cannot repeat the tables
of this section. The test of "The reference in the tree" below repeats a
part of the measurement.

- The jobs have the ranges of the example job of `docs/CLI.md`, the big
  blind against a raise of the button, and every other hand class at the
  weight 0.0001, so that a pack values all 169 classes. The pot is 550
  chips.
- The tree has one bet size on every street, 50, 75 and 75 percent of the
  pot, no raise and no all-in size. One job has one raise on every street.
- Every flop was solved to 1 percent of the pot. The flops are a seeded
  sample of 12 or 36 of the 1,755 flops.
- The same job without any bet gives the showdown share of every class on
  the same flops.

`s` is the showdown share of a class and `y` its solved value divided by
the pot. The errors are those of leaving out one flop at a time.

The mean of `y` divided by the mean of `s`, over the classes of a range:

| Ranges | Stack in pots | Tree | Flops | Out of position | In position |
|---|---|---|---|---|---|
| Caller out of position | 0.30 | no raises | 12 | 0.987 | 1.030 |
| Caller out of position | 1.00 | no raises | 36 | 0.898 | 1.098 |
| Caller out of position | 3.18 | no raises | 12 | 0.856 | 1.164 |
| Caller out of position | 17.73 | no raises | 36 | 0.799 | 1.192 |
| Caller out of position | 17.73 | one raise | 12 | 0.894 | 1.122 |
| Raiser out of position | 17.73 | no raises | 36 | 0.902 | 1.102 |

The errors of these ratios are 0.003 to 0.014.

A line `y = s + k * (s - 1/2) + p` fitted to all 169 classes, each with
the number of its hands:

| Ranges | Stack in pots | Flops | k and p out of position | k and p in position |
|---|---|---|---|---|
| Caller out of position | 1.00 | 36 | 0.40 and -0.018 | 0.36 and +0.060 |
| Caller out of position | 17.73 | 36 | 0.55 and -0.047 | 0.42 and +0.107 |
| Raiser out of position | 17.73 | 36 | 0.54 and -0.033 | 0.62 and +0.100 |

The errors of `k` are 0.03 to 0.08. Over the classes of a range alone, `k`
was between 0.09 and 1.02, and `p` was 0.041 to 0.096 in size, negative
out of position and positive in position.

The mean distance between a fit and `y`, in pots, over the classes of a
range with 36 flops at a stack of 17.73 pots, caller out of position:

| Fit | Out of position | In position |
|---|---|---|
| No adjustment | 0.107 | 0.112 |
| One factor | 0.058 | 0.073 |
| The line | 0.059 | 0.077 |
| A factor for each of five shapes of a class | 0.047 | 0.051 |

- Position is the largest effect. It does not depend on who raised.
- The slope is positive over all classes. Within a range it is not stable.
- The shape of a class, suited, connected or a pair, explains more than
  the line.
- With 12 flops the slope was too high: 0.79 and 0.55 where 36 flops gave
  0.55 and 0.42.
- With one raise on every street, on the same 12 flops, the slope and the
  shift were about a third smaller than without raises.
- On the same 12 flops the slope over all classes was 0.48 with 0.30 pots
  behind, 0.52 to 0.60 with 1.00, and 0.55 to 0.79 with 17.73. The shift
  of the classes of a range was 0.005, 0.04 and 0.08.
- No fit is close. The best leave 0.03 to 0.08 of the pot.

## Considered options

For the form, before the maintainer decided:

- A factor for every position and number of players. The form that pays
  out the pot is the position edge of two players for any number: every
  player but the last keeps a part of its share, and the last gets the
  rest.
- A line in the showdown share through the equal share of the pot, with a
  shift by position.
- A factor by the shape of the hand class, fitted to the solved flops of
  two players.
- No adjustment, and a documentation of the error.

For where the game of an edge is known:

- The solver changes the values that a source returns for a flop of its
  game.
- The model gets a setting "this model values a game of three or more
  players", and whoever builds the model for a solve sets it.
- The edge states the number of players of its game, and the solver fills
  it in.

For the position edge of two players in a game of three or more:

- The line replaces it there.
- The position edge is applied first and the line second.

For the command:

- Options for the slope and the shift, and fields in the settings of a
  result for three or more players only.
- No option and no field yet.

## Decision outcome

### The line

For an edge in a game of three or more players, with `depth` as the
smallest stack behind divided by the pot, `players` as the players of the
edge, and `place` counting them from 0 for the first to act:

    k     = 0.5 * depth / (depth + 0.15)
    d     = 0.05 * depth / (depth + 1.0)
    seat  = 2 * place / (players - 1) - 1
    share = showdown share + k * (showdown share - 1 / players) + d * seat

The share is limited to 0 and 1 and multiplied with the pot after the rake.
The depth is counted with the pot before the rake.

- **What it means.** The pot grows by the part `k` through later betting,
  every player pays an equal part of the growth, and the showdown decides
  the larger pot. A class above the equal share wins more than its share,
  and a class below it wins less.
- **The shift.** The last seat gains 0.05 of the pot and the first seat
  loses 0.05, before the fade. The seats between them are spaced evenly.
  So the first and the last seat are 0.10 of the pot apart with a deep
  stack. "A shift of 0.05 between the first and the last seat" can also be
  read as 0.05 apart. The maintainer confirmed the reading that is built,
  on 2026-12-29. Over all classes the two players of the fits above were
  0.078, 0.154 and 0.133 of the pot apart, and the line puts them 60 to 70
  percent of that apart at the same stacks. The player out of position
  lost about half of what the player in position gained there. The line
  takes from the first seat what it gives to the last.
- **The pot.** The shifts sum to zero and the slope turns around the equal
  share. So what the players are paid on average is as far from the pot as
  before, times `1 + k`, as long as no share meets a limit. No scaling is
  needed, and the values of a player still depend on the ranges of the
  others only.
- **No stack behind.** The slope and the shift are zero, and a main pot
  with a player who is all-in keeps its showdown shares in every bit.
- **Side pots.** The multiway solver gives every pot of a flop as an edge
  of its own, with the amount of that pot and the smallest stack that its
  players have behind. The depth of a side pot is that stack over the
  amount of the side pot, not over all chips of the hand.
- **A depth without a bound.** If the stack divided by the pot is too
  large for a number, the slope and the shift have their full size. Every
  valid edge gets finite values.
- **A class without a hand.** A class that fits no hand of the others, or
  that the sample dealt no hand, keeps the value 0.
- **The numbers.** The slope 0.5 is in the middle of the slopes of two
  players over all classes, 0.36 to 0.62. The shift 0.05 is at the low end
  of the shifts. The half values 0.15 and 1.0 follow the slopes and shifts
  at stacks of 0.30, 1.00 and 17.73 pots. Building the line showed no
  reason against them: the fold of the big blind was 41.5, 41.2 and 41.1
  percent with no fade and with half values of 0.15 and 0.3 for the slope,
  in a prototype that is not in the repository.
- **Settings.** `EquityModel::with_slope` and
  `EquityModel::with_position_shift` set the slope and the shift, and
  `EquityModel::without_line` sets both to 0. A slope of 0 and a shift of
  0 give the showdown shares in the same bits. The half values are
  constants.
- **Arithmetic.** Additions, multiplications, divisions and comparisons
  only (decision record 0015). The values are the same bits on every
  thread, and a solve gives the same bits with any number of threads.
- **Label.** The documentation of `EquityModel` states the line with its
  numbers and how they were fitted. A flop stays labeled as modeled.

### The edge states its game

`Edge` gets the number of players of the game that it belongs to.
`Edge::new` takes the players of the edge as the players of the game, and
`Edge::in_game_of` states a larger game. The multiway solver states the
number of players of its tree for every pot of every flop. The heads-up
solver states nothing, so its edges belong to a game of two.

The equity model puts an edge on the line if its game has three or more
players. An edge of two players in such a game uses the exact equities as
showdown shares and one half as the equal share.

Decision record 0005 makes the source the one way to value an edge.

- A solver that changes the values of a source would value an edge in a
  second place, and it would also change values that come from packs.
- A setting of the model would have to be set by everyone who builds a
  model for a solve. The solver takes a source behind the interface and
  cannot set it. A caller who forgets it gets a game that is valued by two
  rules, without a sign.
- With the game in the edge, the solver says what it knows about the
  position, and the source decides what it means. Any other source can use
  the same fact. This adds one field to the description of a position. It
  takes nothing from the interface, and a source that does not read the
  field answers as before.

A consequence: the same pot, stack and ranges have two values, by their
game. `LineValues` and `LibraryValues` answer an edge of two players from
a pack without a look at its game, and hand every other edge to the model
as they got it. Values that are stored in a pack are never on the line. A
hand class that the pack does not hold is filled from the model with the
same edge, so in a game of three or more players that class is on the
line next to stored values that are not. No command builds such a source
for a game of three or more players today.

### The position edge

The position edge of two players stays as it is. In a game of three or
more players it is applied first, and the line moves the shares that it
leaves. Both move value to the player in position, so with a position edge
above 0 the two add up. The default position edge is 0, and with it the
line alone decides. `--position-edge` of `solve preflop` keeps its meaning
for a flop of two players.

### The command

`solve preflop` gets no option for the slope and the shift, and the
settings of a result do not state them. Decision record 0013 says that a
result never leaves a field out. A new field would then change the bytes
of a result of two players, which must stay as they are. The library has
both settings. The command already has no option for the number of deals
of the model and for their seed, for the same reason. A result of three or
more players therefore depends on defaults of the model that it does not
state.

### Why the other forms were not chosen

Measured once with a prototype that is not in the repository, on three
players at 100 big blinds with the default options and the line on flops
of three players only.

- A factor of 0.8 for every seat but the last, with the rest for the last
  seat, made the big blind fold 44.3 percent. The first seat then raised
  39.5 percent of its hands, from 34.5, the largest gain of a seat after
  300 iterations was 0.0142 big blinds, from 0.0124, and the target of
  0.01 was reached after 610 iterations, from 570.
- Out of position the strongest fifth of the hands realized 0.98 to 1.02
  of its share with two players. A factor of 0.8 takes a fifth from them.
- That form gives the weakest hands of the last player the largest gain.
  With two players the weakest fifth in position realized 0.40 of the pot,
  and that form gives 0.47.
- A middle seat has no counterpart with two players. With factors of 0.85,
  1.0 and 1.15, scaled so that the pot is paid out, the big blind folded
  8.9 percent.
- A factor by shape needs five numbers for each position from one pair of
  ranges and does not pay out the pot without scaling. Nothing shows that
  the factor of a pair holds with more players.

### The reference in the tree

Three ignored tests of `reisko-study`, in `tests/realization.rs`, repeat a
part of the measurement. Their names start with
`the_line_is_closer_to_solved_flops_than_the_showdown_share`. Their job is
`crates/reisko-study/tests/data/job-realization.json`: the ranges and the
tree of the measurement without raises, and six flops that were chosen by
hand for different textures. Each test solves the job with and without
bets at one spot. For the hand classes of a range it compares the solved
share of the pot with the showdown share and with the line in its form
for two players, with the default settings. The numbers are mean
distances in pots, each class with the number of its hands.

| Spot | Player | On the line | Showdown share |
|---|---|---|---|
| Caller out of position, 17.73 pots behind | out of position | 0.097 | 0.135 |
| | in position | 0.088 | 0.123 |
| Caller out of position, 1.00 pot behind | out of position | 0.053 | 0.078 |
| | in position | 0.057 | 0.085 |
| Raiser out of position, 17.73 pots behind | out of position | 0.130 | 0.166 |
| | in position | 0.106 | 0.120 |

The tests hold every distance on the line below the distance of the
showdown share, and both within 0.01 of these numbers. In the measurement
with 12 and 36 flops the line was closer in all 12 cases of six spots and
two players: 0.024 to 0.103 on the line against 0.058 to 0.137. Over all
169 classes the line was closer in 10 of these 12 cases.

So the line is closer to solved play of two players than the showdown
share is, and it is still 0.05 to 0.13 of the pot away on average. The
tests compare the form of the line for two players. They cannot compare a
flop of three players with anything.

The tests are ignored, because each solves 12 flops with all hands, and
no workflow runs ignored tests. So the bound against solved flops is
checked only when someone runs them, and a change that breaks it is not
caught by a pull request.

The six flops of a spot were picked by hand and are too few to tell a
positive slope from none: in the measurement 12 flops gave slopes of 0.79
and 0.55 where 36 flops gave 0.55 and 0.42. The tests show that the line
is closer than the showdown share on these flops. They do not fit the
slope.

### What changes in a solution

`reisko solve preflop --players 3 --stack 10000` with the seeds 0, 1 and 2
of the deals, and `reisko solve preflop --players 6 --stack 2000 --threads
2`, with the default options. The shares are shares of all 1,326 hands.
"Before" is the command of the commit before this change.

| Three players at 100 big blinds | Before | On the line |
|---|---|---|
| The big blind folds to a raise of the button and a call of the small blind | 3.0, 4.1 and 2.0 percent | 37.0, 41.0 and 41.3 percent |
| The big blind calls there | 87.6, 84.0 and 88.2 percent | 50.8, 45.9 and 47.4 percent |
| The big blind folds to a raise of the button after a fold of the small blind | 0.0, 0.1 and 0.0 percent | 48.5, 49.9 and 47.7 percent |
| The first seat raises | 34.5, 30.6 and 32.5 percent | 45.0, 43.1 and 43.5 percent |
| The small blind calls a raise of the button | 32.3, 29.9 and 32.8 percent | 18.9, 19.9 and 19.7 percent |
| Largest gain of a seat after 300 iterations, in big blinds | 0.0124, 0.0104 and 0.0116 | 0.0108, 0.0113 and 0.0116 |
| Iterations to the target of 0.01, seed 0 | 570 | 340 |
| What the seats win together, in big blinds a hand | 0.013, 0.004 and 0.012 | 0.040, 0.030 and 0.024 |

| Six players at 20 big blinds, 300 iterations | Before | On the line |
|---|---|---|
| The big blind folds to a raise of the button and a call of the small blind | 4.8 percent | 38.0 percent |
| The big blind calls there | 79.9 percent | 46.1 percent |
| The big blind folds to a raise of the button after a fold of the small blind | 0.5 percent | 54.7 percent |
| The first seat raises | 11.1 percent | 15.0 percent |
| The button raises after three folds | 7.1 percent | 25.7 percent |
| The small blind calls a raise of the button | 21.5 percent | 10.7 percent |
| Largest gain of a seat after 300 iterations, in big blinds | 0.0305 | 0.0379 |
| What the seats win together, in big blinds a hand | 0.014 | 0.035 |

Neither solve of six players reaches the target of 0.01 big blinds in 300
iterations. Longer solves were not run.

- The folds of the big blind are the purpose of the change. The test
  `the_big_blind_folds_a_part_of_its_hands_to_a_raise` of `reisko-preflop`
  pins the two folds of the seed 0: between 30 and 48 percent in the pot of
  three, and between 40 and 58 percent in the pot of two.
- The first decisions change too, and more than with the line on flops of
  three players alone. The button raises 45 percent of its hands instead
  of 34. A raise now makes the big blind fold half of its hands when the
  small blind is gone, and the button gains the shift in every pot.
- The small blind calls a raise far less often. It is the first seat of
  every flop that it reaches and loses the shift there.
- The default command of three players still ends at its limit of 300
  iterations with "target missed", with a largest gain of 0.0108 big
  blinds. It reaches the target after 340 iterations, where it needed 570
  before. The default limit is not changed here (issue 217).
- The seats of a game win nothing together if every pot is paid out
  exactly. In these solves they win 0.013 big blinds a hand together
  before and 0.040 on the line, with the seed 0. "The values of a solve
  are in-sample" below has the cause.

The numbers of the seeds 1 and 2, and the rows of the first seat and of
the small blind, are not pinned by a test. They were measured once with
the command.

The fold follows the slope. Measured once with the default slope changed
in the code, seed 0: the big blind folds 18.3, 37.0 and 53.3 percent in
the pot of three with slopes of 0.25, 0.5 and 0.9. The test of the folds
fails for 0.25 and for 0.9. With a shift of 0 the fold in the pot of two
is 37.3 percent instead of 48.5, and the test fails too. Measured once
with a prototype that is not in the repository, with the line on flops of
three players only and no shift: 26.2, 30.9, 41.5, 49.0, 53.2 and 58.2
percent with slopes of 0.25, 0.35, 0.5, 0.65, 0.75 and 1.0. Before the
change, 40 percent of the hands of the big blind had a showdown share
between 0.226 and 0.276 in the pot of three, so a hundredth of a share
moves the fold by about 8 points. That distribution was measured once
too, from the result of the command before the change, and nothing in
the tree repeats it.

The ignored test
`the_seed_of_the_model_moves_a_solution_on_the_line_as_documented` of
`reisko-preflop` measures what the larger sampling error does to a
solution of three players at 100 big blinds, as decision record 0027 did:
the mean distance of the frequencies of the first decision between
solutions with three seeds. On the line another seed of the model moves a
frequency by 0.009 and another seed of the 50,000 deals of the solver by
0.049. Without the line the two numbers are 0.010 and 0.026, in the test
of decision record 0027, which now asks the model without the line. So
another seed of the model moves the first decisions no more than before,
and another seed of the deals moves them about twice as much.

That is a statement about the first decisions only. A decision after a
flop of three players depends on the sample of the model more. Measured
once on 2026-12-28 with a program that is not in the repository: with
16,000 deals of the model and the same deals of the solver, the big blind
folded 42.7 percent in the pot of three instead of 37.0.

### The values of a solve are in-sample

The seats of a game win nothing together if every pot is paid out exactly.
In the solve of three players with the seed 0 they win 0.013 big blinds a
hand together before the change and 0.040 on the line. Measured once, on
2026-12-28, with a program that is not in the repository: a walk over the
50,000 deals of the solver with the final strategy. It gives the same
sum, 4.045 chips a hand, where 100 chips are one big blind.

- Fewer hands reach a flop on the line, not more. Before the change 72.4
  percent of the hands reached one, 62.5 as a flop of two players and 9.9
  as a flop of three. On the line 44.1 percent do, 39.8 and 4.3.
- The limits lower the sum, by 0.154 chips a hand. No share met the limit
  0, and 1.0 percent of the hands of a seat at a flop met the limit 1. The
  shifts sum to zero in every edge.
- The cause is that a strategy fits its own sample, and that the line
  multiplies what the fit gains by `1 + k`.

| Paid above the pots, in chips a hand | Before | On the line |
|---|---|---|
| Flops of two players, at showdown shares | 0.889, or 0.24 percent of the pot | 1.405, or 0.54 percent |
| Flops of three players, at showdown shares | 0.410, or 0.53 percent | 1.411, or 4.0 percent |
| The same times `1 + k`, two and three players | | 2.095 and 2.105 |
| Cut at the limits, two and three players | | -0.148 and -0.006 |
| Sum | 1.298 | 4.045 |

- **Flops of three players.** The strategy fits the sampling error of the
  model. Near indifference, the hand classes whose share was sampled too
  high are the ones that call. The same ranges valued with another seed
  of the model are paid 0.189 chips a hand above the pots, and with
  64,000 deals of the model 0.274, against 1.411 with the seed of the
  solve. With the seed of the solve the excess grows with the slope: 1.9,
  4.0 and 5.3 percent of the pot with slopes of 0.4, 0.5 and 0.6.
- **Flops of two players.** Their equities are exact, so the model adds
  no error. The strategy fits the 50,000 deals of the solver, and the
  values are counted on those deals. The strategy of the seed 0 on fresh
  deals, with the seeds 100, 101 and 102, is paid 0.568, 0.172 and 0.154
  chips a hand above the pots instead of 1.947.
- **Before the change** the same held: 1.298 chips a hand in the sample
  against 0.53, 0.42 and 0.58 on fresh deals.
- **By edge**, in the sample: the pot of 750 chips after a raise and two
  calls, which 4.1 percent of the hands reach, pays 5.9 percent above the
  pot on the line and 0.4 percent before. The pot after a fold, a raise
  and a call pays 0.7 percent above against 0.3, and the pot after a
  raise, a fold and a call 0.4 against 0.2.
- **Out of the sample** the line pays the pots within about 0 to 0.6
  chips a hand.

So the values of the seats that a solve reports are in-sample numbers and
optimistic: by about 0.04 big blinds a hand in sum for three players at
100 big blinds, which is four times the target for the largest gain. The
documentation of `solve_multiway` said that the gains are larger on other
deals. It now says the same of the values.

### What it costs

The line is one multiplication and a few additions for each of the 169
classes of a player, after 1,000 sampled deals. Solves with `reisko solve
preflop` before and after, in turn, on the Intel N95 of the benchmarks
while the machine ran other work. The time is the user time of the
command.

| Solve | Before | On the line | Load average |
|---|---|---|---|
| Three players, 100 big blinds, 300 iterations, one thread, three runs each | 9.80, 9.89 and 9.84 s | 10.64, 10.60 and 10.84 s | 20 to 24 |
| Six players, 20 big blinds, 300 iterations, two threads, one run each | 505 s | 520 s | 3 to 6 |

The solve of three players takes 8 to 10 percent more processor time and
the solve of six players 3 percent more. The solutions are other ones, so
these times compare two different solves, and the three-player pairs ran
at a load average of 20 to 24. Where the extra time goes was not measured.
Fewer hands reach a flop on the line: see "The values of a solve are
in-sample" above. In a prototype with the line on flops of three players
only, whose first decisions stayed as they were, 300 iterations took 10.6
to 10.7 s against 10.2 to 10.7 s before.

### Stored results

No stored data depends on the values of a flop in a game of three or more
players, as in decision record 0027.

- A plain solve of two players keeps every bit: `solve preflop` with two
  players, `reisko iterate`, the push/fold solvers, and the values that
  come from packs. The snapshot of `solve preflop` in the tests of the
  command is of two players and stays as it is.
- The bits that the tests of `reisko-values` pin for a flop of three
  players are those of the showdown shares. They stay as they are, and the
  test now asks the model without the line for them. A second set of
  pinned bits is new: the same flop on the line.
- `solve preflop` of three or more players writes its result to the
  terminal. Such a result changes, and a result that was saved before
  cannot be told from a new one by a field. The change is named in the
  changelog as a change of results.

### What is not verified

- Whether the new folds are right. The repository has no solution of three
  or more players after the flop. The line is fitted to games of two
  players, and its use for three or more players is an extrapolation.
- The slope for three or more players, the equal share as the center, and
  the shift of a seat between the first and the last.
- Any effect of the shape of a hand with three or more players.
- The values of two players for larger trees, tighter targets, all flops
  and other ranges than those of the measurement.
- Whether a plain solve of two players should be on the line. It is not,
  by the decision of the maintainer, and it has the same defect: the big
  blind folds no hand to a raise there.

### Consequences

- Good: a player who closes the betting no longer calls with nearly every
  hand, in a pot of three and in a pot of two of the same game.
- Good: one game is valued by one rule.
- Good: for given ranges the players are still paid the pot on average as
  closely as the sample allows, and the values of a player still depend on
  the ranges of the others only. Out of the sample of a solve the line
  pays the pots within about 0 to 0.6 chips a hand.
- Good: the same bits on every platform.
- Bad: inside a solve the pots are paid out less exactly than before. The
  strategy fits the sample, and the line multiplies the gain of the fit.
  In the solve of three players the pot after a raise and two calls pays
  5.9 percent above the pot in the sample, where it paid 0.4 percent. The
  values of the seats that a solve reports are optimistic by about 0.04
  big blinds a hand in sum, four times the target for the largest gain.
- Bad: a solve takes more processor time: 8 to 10 percent more for three
  players and 3 percent more for six, measured in turn on a busy machine
  with solutions that differ. The cost of the line alone was not
  measured.
- Bad: every result of three or more players changes.
- Bad: the strategies follow the slope closely, and no reference fixes the
  slope for three or more players.
- Bad: the sampling error of a share and of the sum of the shares grows by
  the factor `1 + k`, and another seed of the deals of the solver moves
  the first decisions of three players about twice as much as before.
- Bad: the reference against solved flops of two players is in ignored
  tests that no workflow runs.
- Bad: the same pot, stack and ranges have another value in a game of two
  players than in a game of three. A plain solve of two players still
  values a hand by its showdown share.
- Bad: a result of three or more players does not state the slope and the
  shift that it was made with.
- Open: options of the command for the slope and the shift, a term for the
  shape of a hand class, and the line for a plain solve of two players
  (issue 218).
