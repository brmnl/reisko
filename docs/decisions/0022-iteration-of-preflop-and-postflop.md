---
status: proposed
date: 2026-12-24
---

# Preflop and postflop are iterated by a command with packs between the rounds

## Context and problem statement

The PRD values a heads-up flop with stored postflop solutions. These
solutions depend on the ranges that the preflop strategy brings to the flop,
and the preflop strategy depends on the values. So preflop and postflop are
solved in turn until the ranges stop changing
([issue 161](https://github.com/brmnl/reisko/issues/161)).

The parts existed: the preflop solver takes any source of position values,
a job solves the flops of one situation into a pack, and a pack gives the
value of every hand class at the start of the flop. The loop was missing.

The maintainer decided the frame: a command `reisko iterate` runs the
rounds with packs on disk between them and reuses resume, split and merge.
A round may use a subset of the flops, and the result states the sampling
error. Only heads-up trees are iterated.

This record fixes what the frame left open.

## Considered options

For the ranges that the flops of a round are solved for:

- The ranges of the last preflop solution. Tried first, also with a fixed
  step toward them: the ranges did not settle. A preflop solve takes the
  values of its flops as fixed, so a hand class that is worth nearly the
  same with two actions moves from one to the other with a small change of
  its values. In a case of ten big blinds with half a step per round, the
  mean distance between the ranges of a solution and the ranges of its
  flops stayed between 0.09 and 0.15 for five rounds.
- The mean of the ranges of all rounds so far, as regret minimization takes
  the mean of its strategies.

For the classes that a range does not hold:

- Give every hand class a place in the ranges of every job, with the
  smallest weight at least.
- Leave a class without a weight out of the job and value it with the
  model. Tried first: a class that entered a line got a solved value, which
  was lower than the value of the model for the classes outside, and the
  range moved on to those from round to round.

For the sampling error and the stop:

- State the standard error of the class values, and compare it with the
  tolerance by a rule of thumb. The two have different units: big blinds
  and a share of the hands of a class.
- Measure what the error does to the ranges: solve preflop once more with
  every value moved by its standard error.

For the directory:

- One flat directory with the rounds, the jobs and the packs, which the
  command never removes anything from.
- A directory per round, and an option that removes the packs of earlier
  rounds.

## Decision outcome

### The input

One JSON file, the iteration file, read as strictly as a job file: an
unknown field is refused, every number has bounds, and an error keeps at
most 200 characters of the input. It holds the preflop table and tree of
two players, the settings of the model, a template for the jobs
(`rake`, `tree`, `solve` and `pack` of a job file, checked by the reader of
job files), the flops, the lines to solve, the round limit and the
tolerance. The type is `reisko_cli::Iteration`, and it has a fuzz target.

### The loop

1. Round 1 solves preflop with the equity model at every flop.
2. For every line that is solved, a job gets the pot and the stack of the
   line and the mean of the ranges that the preflop solutions of all rounds
   so far bring to its flop. `generate` solves the job into a pack.
3. The next round solves preflop with the class values of these packs.
4. The rounds stop when the ranges of the jobs change by at most the
   tolerance, when they change by no more than the sampling error explains,
   at the round limit, or after one round if no line is solved.

The final result is the preflop solution of the last round. Its flops were
valued by the packs of the round before.

### The ranges of a job

A weight of a hand class is how often the seat takes the line with it, as a
share of the largest weight, rounded to the four decimals of range
notation. Every class gets the smallest weight, 0.0001, at least. So a pack
values all 169 classes of both players, and a class that the seat never
plays on the line still has a solved value that says what entering the line
would be worth.

The price is that every flop is solved with all 1,326 hands of both
players. The setting `min_weight` leaves out the classes below a share of
the largest weight. Such a class is valued by the model, and the line is
then labeled `partly_solved`. A class that the job of the round before held
stays in the range.

### The measure of change

For every line that reaches the flop, every seat and every hand class, a
range holds how often the seat takes the line with the class, a number from
0 to 1. The difference of two sets of ranges is the mean difference of such
a number over the lines, the seats and the 1,326 hands, and the largest
difference. It covers the modeled lines too.

Every round states two differences:

- `change`: how far the ranges of the jobs moved since the round before.
  The rounds stop when its mean is at most the tolerance. The largest
  difference is stated and not used, because one class can keep moving
  between two actions.
- `distance`: how far the ranges of the preflop solution of the round are
  from the ranges that its flops were solved for.

In round `k` the change is one `k`-th of the distance. So the change falls
with the rounds also if the distance does not, and the stop does not prove
an equilibrium. The distance is stated for that reason: it is the number
that says how well the last solution and its values fit together.

### Lines and edges

The preflop solver asks for values with a pot, a stack and the ranges. The
source of an iteration answers an edge from a pack only if the pot and the
stack are those of the line of the pack, in whole chips, without scaling.
A line that shares its pot and stack with another line of the tree is not
solved, because the two could not be told apart. So an edge never gets the
values of another line.

A line stays modeled if the iteration does not list it, if it shares its
pot and stack, or if it is reached in a smaller share of the deals than
`min_reach`. A line that was solved once stays solved. A line that ends
with an all-in and a call has no flop decision and is exact in the preflop
solver.

The result labels every line of every round as `solved`, `partly_solved`
or `modeled`, with the reason, and states the share of each range that the
pack has no value for.

### The subset of flops

The flops are all 1,755, a list, or a sample: a number of flops drawn with
a seed, each flop with the same chance and none twice. Every round and
every line uses the same flops. A flop that the ranges of a job cannot be
dealt on is left out of that job and counts with no weight.

In the value of a class, a flop counts with the number of actual flops that
it stands for. The value is a ratio of two sums over the sample, and
`Library::class_values` in `reisko-study` states its standard error with
the formula of a ratio estimator for a sample without replacement. A test
draws 40 samples of 25 from a set of 45 solved flops and checks that the
distance to the value of all 45 is distributed as the stated error says.

The result states the error per line in big blinds: the largest error of a
class and the mean over the classes. For a list of flops no error is
stated, because a list is not a sample.

### The tolerance and the sampling error

The sample is the same in every round, so the rounds can settle below any
tolerance. That would claim more than the sample knows. From the second
round on, the command therefore solves preflop a second time with every
class value moved by its standard error, up or down by a seeded coin, and
measures how far the ranges of the jobs move. If they changed by more than
the tolerance but by no more than that, the rounds stop with the reason
`sampling_error`, and the result says that more flops help and more rounds
do not. This is one draw and not a bound.

### The directory

One flat directory, protected like the work directory of `generate`: the
same lock file with the mark, a check before every write that the directory
is still the one that was locked, and every file written under a temporary
name first. It holds the iteration, a state with the date of the first
start, and for every round a round file, the preflop solution, and the job
and the pack of every solved line. The packs are written by the code of
`generate` with its own work directory.

The command removes nothing. The packs of all rounds stay, and there is no
option to prune them: a user removes what is not needed any more.

A round file is written when the preflop solve of the round is done. A run
that starts reads the round files, takes every pack that is in place, and
goes on where the files end. A run that is finished answers from its round
files without solving. The result depends on the iteration file only: not
on the number of threads, the number of runs or the date.

### Several machines

`--jobs-only` writes the job files of the next round and stops. A job file
can be split, its parts generated anywhere, and the packs merged to the
path of the pack of the line. The command takes any file there that is the
complete pack of the job from this version of the solver, also one that
`merge` wrote. The preflop solves and the bookkeeping run on one machine.

### Consequences

- Good: every number of the loop is on disk in a documented form, and a
  round is a set of ordinary jobs.
- Good: with the default settings a solved line has a solved value for
  every class.
- Bad: a round with full ranges is as expensive as the flop solver is. One
  flop with all hands of both players and a tree with one bet size on the
  flop took 90 to 120 seconds for 30 iterations, on an Intel N95 with four
  threads while the machine ran other work, at a load average above 9.
- Bad: the loop is not proven to converge. The ranges of the jobs settle
  because they are a mean. The ranges of a single preflop solution can stay
  at a distance from them, and the result states that distance.
- Bad: the final preflop solution is that of the last round, not a mean of
  the solutions of all rounds.
- Bad: an iteration that stopped at its round limit cannot be extended in
  place. It is started again with a higher limit in another directory.
- Bad: the exploitability that is stated is that of the preflop strategy
  within the values of its round. It does not include what the postflop
  strategies of the packs leave open.
