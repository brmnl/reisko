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

For what the iteration hands out, and what the flops are solved for:

- The preflop solution of the last round, with flops solved for the ranges
  of that solution. Tried first, also with a fixed step toward the new
  ranges: the ranges did not settle. A preflop solve takes the values of
  its flops as fixed, so a hand class that is worth nearly the same with
  two actions moves from one to the other with a small change of its
  values. In a case of ten big blinds with half a step per round, the mean
  distance between the ranges of a solution and the ranges of its flops
  stayed between 0.09 and 0.15 for five rounds.
- The preflop solution of the last round, with flops solved for the mean of
  the ranges of all rounds. The second version: the mean ranges settle, but
  the solution that is handed out stays at a mean distance of about 0.1
  from the ranges that its flops were solved for. A stop on the change of
  the mean ranges would then name a result that does not fit its own packs.
- The mean of the preflop strategies of all rounds, as regret minimization
  takes the mean of its strategies, with flops solved for the ranges of
  that mean strategy.

For the measure and the stop:

- The change of the ranges between two rounds. With a mean over the rounds
  it falls as one over the number of rounds by construction, so it does not
  show an equilibrium.
- The exploitability of the strategy that is handed out, within the values
  of the newest packs.

For the classes that a range does not hold:

- Give every hand class a place in the ranges of every job, with the
  smallest weight at least.
- Leave a class without a weight out of the job and value it with the
  model. Tried first: a class that entered a line got a solved value, which
  was lower than the value of the model for the classes outside, and the
  range moved on to those from round to round.

For the sampling error:

- Compare the standard error of the class values with the target by a rule
  of thumb.
- Measure what the error does to the measure: evaluate the strategy once
  more with every value moved by its standard error.

For the directory:

- One flat directory with the rounds, the jobs and the packs, from which
  the command never removes a pack, a job or a round.
- A directory per round, and an option that removes the packs of earlier
  rounds.

## Decision outcome

### The input

One JSON file, the iteration file, read as strictly as a job file: an
unknown field is refused, every number has bounds, and an error keeps at
most 200 characters of the input. It holds the preflop table and tree of
two players, the settings of the model, a template for the jobs
(`rake`, `tree`, `solve` and `pack` of a job file, checked by the reader of
job files), the flops, the lines to solve, the round limit and the target
of the exploitability. The type is `reisko_cli::Iteration`, and it has a
fuzz target.

### The loop

1. Round 1 solves preflop with the equity model at every flop.
2. The mean of the preflop strategies of all rounds so far is taken. For
   every line that is solved, a job gets the pot and the stack of the line
   and the ranges that this mean strategy brings to its flop. `generate`
   solves the job into a pack.
3. The next round solves preflop with the class values of these packs.
4. The rounds stop when the mean strategy is exploitable by at most the
   target, when the sampling error hides the rest, at the round limit, or
   after one round if no line is solved.

### The result is the mean strategy

The result is the mean of the preflop strategies of all rounds. At every
decision, the frequency of an action for a hand class is the mean over the
rounds, each round weighted with how often its strategy brings the class to
the decision. The ranges of this strategy at every node are then the mean
of the ranges of the rounds, so the command keeps the mean ranges at every
node of the preflop tree and reads the strategy from them.

The strategy that is handed out and the ranges that the jobs are solved for
are therefore the same thing by construction, up to what a job does to a
range: the rounding of a weight to four decimals, the smallest weight for
every class, and `min_weight`.

The mean strategy of every round is written in the form of `solve preflop`.
The solution of the round itself stays next to it.

### The measure is the exploitability of the mean strategy

Every round evaluates the mean strategy within the values of the round:
what each seat gains with an exact best response before the flop, with the
flops valued by the packs of the round before and by the model where a
line is modeled. The exploitability is the mean of the two gains, in big
blinds. `reisko_preflop::evaluate_heads_up` does this for any given
strategy. It uses the evaluation of the solver and does not change what
`solve_heads_up` returns.

The packs of a round were solved for the mean strategy of the round before.
Every round states how far the ranges of the mean strategy moved since
then, as `change`, and the result states the change of its last round as
`remaining_change`. In round `k` the change is one `k`-th of `distance`,
the distance of the ranges of the solution of the round from the ranges
that its flops were solved for. The change is reported and stops nothing.

The target is a field of the iteration file, in big blinds, with a default
of 0.01: ten times the default target of a preflop solve, and of the size
of what a flop that is solved to 0.3 percent of a pot of 3 to 5 big blinds
leaves open. The first round cannot stop the rounds at the target, because
its flops are valued by the model alone. The reasons of a stop are
`target`, `sampling_error`, `round_limit` and `no_lines`. None of them
claims convergence. A first round after which no line is solved stops with
`no_lines`, also with a round limit of 1. A stop at the limit says that
the strategy is above the target only if packs valued the last round and
its number is above the target.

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

An error of 0 is stated only for all flops. A class for which the sample
shows no spread has no error, and the line names it: a class with hands on
fewer than two flops of the sample, or with the same value on every flop.
A sample of one flop has no error at all. With few flops the stated error is too
small: with 5 of 45 flops, 82 percent of the values were within two stated
errors, and with 2 of 45 flops 55 percent. With 10 flops it was 90 percent
and with 25 flops 93 percent. A sample of fewer than 10 flops is therefore
marked as small, and its errors carry a warning and stop nothing.

### The target and the sampling error

The exploitability is measured within values that have a sampling error.
From the second round on, the command evaluates the mean strategy a second
time with every class value moved by its standard error, up or down by a
seeded coin, and states how far the exploitability moves. If the
exploitability is above the target by no more than that, the rounds stop
with the reason `sampling_error`, and the result says that more flops help
and more rounds do not. This is one draw and not a bound. It needs no
second preflop solve. The move is stated, and can stop the rounds, only if
every pack of the round has at least 10 flops and an error for every class.

### The directory

One flat directory, protected like the work directory of `generate`: the
same lock file with the mark, a check before every write that the directory
is still the one that was locked, and every file written under a temporary
name first. It holds the iteration, a state with the date of the first
start, and for every round a round file, the preflop solution, and the job
and the pack of every solved line. The packs are written by the code of
`generate` with its own work directory.

What goes from the directory is the work directory of a pack, by the code
of `generate` when the pack and its report are written, and the temporary
files of a run that was killed: a regular file with the name of a file of
the command, the number of a process and `.tmp`, removed at the start of a
run that holds the lock. A run also removes what has the temporary name of
a file at the moment at which it writes that file. The lock covers the
runs of `iterate` only: a `reisko merge` into the directory that runs
while a run starts loses its temporary file and fails. The packs, the jobs
and the files of all rounds stay, and there is no option to prune them: a
user removes what is not needed any more.

A path is never trusted. A pack is used only if it is the complete pack of
the job of its line and round, and a work directory only if it holds that
job, with a state or without one. Anything else at such a path stops the
run and is neither used nor removed.

A pack that is in place is taken as it is. It is never solved again and
never replaced, wherever it came from, and a merged pack needs no report.
A work directory next to it is finished only if it is what a killed run of
this pack left: its parts give the bytes of the pack, and the report is
then written, or the pack and its report are what the directory wrote, or
the directory is empty or holds only its lock file. Any other work
directory of the job next to the pack stops the run, and both stay. This
was decided after a review found that a pack merged from parts was solved
again and replaced when a stopped work directory of the same job lay next
to it.

The memory of the largest job that a round can ask for, with every hand
class in both ranges, is checked before anything is solved: before a
directory is created, and in a directory with a started iteration before
the first round that is not there. A run that is finished solves nothing
and answers with any memory limit. The memory limit of a flop and the
limit of the nodes of the preflop tree may change between two runs on one
directory, because they change no result. Nothing else may. The job of a
line whose pack is not in place is written again and states the new memory
limit. A pack states the limit with which its generation started: the new
one if it is started after the change, and the old one if its generation
was stopped before the change and goes on from its work directory. The
limit of the nodes is stated in no file of a round: the preflop solutions
state the number of nodes of the tree in its place. A directory with a
started iteration is opened before the check of the memory: it takes the
limits of the iteration file, and the temporary files of a killed run go,
also in a run that then fails the check and in a run on a finished
directory.

A round file states the checksum of each of its two solutions and, as its
last field, the checksum of its own bytes before that field. A round file
or a solution that is not what its round wrote is refused, as a damaged
pack is. This was decided after a review found that a changed number or a
changed reason of a stop in a round file was taken without a word.

A round file is written when the preflop solve and the evaluation of the
round are done. A run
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
- Bad: a round with full ranges is as expensive as the flop solver is. In
  one measurement, a flop with all hands of both players and a tree with
  one bet size on the flop took 90 to 120 seconds for 30 iterations, on an
  Intel N95 with four threads while the machine ran other work, at a load
  average above 9.
- Bad: the loop is a damped search for a fixed point without a proof of
  convergence. What was measured is stated above.
- Bad: the mean strategy gives every round the same weight, also the first
  one, whose flops were valued by the model alone.
- Bad: an iteration that stopped at its round limit cannot be extended in
  place. It is started again with a higher limit in another directory.
- Bad: the exploitability that is stated is that of the mean strategy
  within the values of its round. It does not include what the postflop
  strategies of the packs leave open.
