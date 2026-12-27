# Glossary

The terms of the project in plain words, in alphabetical order. The
documentation of the crates uses them in the same sense.

## Best response

The strategy that wins the most against a given strategy of the other
player. The solvers compute it exactly to measure a solution. See
[exploitability](#exploitability).

## Canonical flop

Suits have no strength, so flops that differ only by a renaming of suits are
played in the same way. The canonical flop is the one form that stands for
all of them. The 22,100 flops have 1,755 canonical flops, and a job and a
pack name a flop by this form.

## Decision

A point in a betting tree where a player chooses an action. A pack stores
every decision of the flop: how often each hand takes each action, and what
each action is worth for the hand. A decision is found by its
[line](#line).

## Edge

A point where a solver stops although the hand goes on. The preflop solver
stops where a line reaches the flop, for example. At an edge the solver asks
for [position values](#position-values).

## Equilibrium

Strategies for all players such that no player can gain by changing only
that player's strategy. In a game of two players without rake, a player who
follows an equilibrium strategy cannot be beaten on average over both
positions. The solvers look for an equilibrium and state how close they came.

## Equity model

The simple source of [position values](#position-values) of the project:
every hand class gets the share of the pot that it wins at a showdown
against the ranges of the other players, as if all were all-in at the
[edge](#edge). For two players the share is exact. For three or more
players it is a mean over deals that are sampled with a seed, so it has a
sampling error, which the documentation of the model states.

In a game of three or more players the model does not stop at the showdown
share. It moves every share along a [line](#line-of-the-equity-model) that
stands for the betting after the edge. A game of two players keeps its
showdown shares. It is a model and not a solution: the line is fitted to
solved flops of two players, and nothing in the project can check it for
three or more.

## Exploitability

How far a strategy is from an [equilibrium](#equilibrium). It is what a
player could gain on average by switching to a
[best response](#best-response), as the mean over the two players, in chips
or as a share of the pot. It is zero at an equilibrium. Every solution for
two players states it, computed with an exact best response.

## Gain from deviating

What one player could gain on average by changing only that player's
strategy while the others keep theirs. A game with three or more players,
with rake or with tournament prizes can have many equilibria, and a solver
is not guaranteed to reach one. A result for such a game states this gain
for every player. If every gain is zero, the result is an equilibrium.

## Hand class

One of the 169 starting hands when suits are not told apart: a pair such as
`QQ`, a suited hand such as `AKs` or an offsuit hand such as `AKo`. A pair
stands for 6 hands, a suited class for 4 and an offsuit class for 12.

## ICM

The Independent Chip Model. It converts the chip stacks of a tournament into
shares of the prize money. The chance that a player finishes first is the
player's share of the chips, and the lower places follow by the same rule
among the players that are left. With ICM a solver values a stack by its
prize money and not by its chips.

## Job

The description of what is solved for one [pack](#pack): one
[situation](#situation), the flops it is solved on, the target accuracy and
the limits of the solve. A job is a JSON file that the command
`reisko generate` reads. The manifest of the pack keeps the job.

## Line

The actions that were taken so far, in order, for example "check, bet 33,
call". A line leads from the start of a betting tree to one of its nodes, so
it names a [decision](#decision) without the number of the node.

## Line of the equity model

How the [equity model](#equity-model) values a flop in a game of three or
more players. The showdown share of a hand class is moved along a straight
line through the equal share of the pot, which is one third for three
players: a class above it gets more than its showdown share, and a class
below it gets less. A later seat gets a little more than an earlier one.
Both effects fade when little is left behind. The line has two settings,
the slope and the position shift. It is fitted to solved flops of two
players, and its use for three or more players is an extrapolation.

## Live solve

A solve that an application runs when it needs the answer, as opposed to a
solve whose result is stored in a pack. Packs hold the decisions of the flop
only, so the turn and the river are solved live. A live solve has budgets:
an iteration limit, a limit of the memory of its stored values, and a time
limit that the caller enforces.

A live solve of the turn is a [safe re-solve](#safe-re-solve) if the pack
holds the [values at the start of the turn](#values-at-the-start-of-the-turn),
and a [solve from ranges](#solve-from-ranges) if not. Every answer states
which of the two it is.

## Manifest

The description that every [pack](#pack) carries. It holds the format
version, the solver version, the [job](#job), the exploitability that each
flop reached, the date, the hashes of the content, and the license and the
origin of the data.

## Pack

A file with the stored solution of one [situation](#situation): the
decisions of the flop, for each flop of its [job](#job) and for every hand.
A pack is never changed after it is written, and it carries a
[manifest](#manifest). An application looks up a single decision without
reading the whole file.

## Position values

What a position is worth for every hand class of every player at an
[edge](#edge). One interface answers this for all solvers, so the source of
the values can change without a change to a solver. Every answer says
whether its values were solved or come from a model.

## Safe re-solve

A new solve of the game below a node of a stored solution, for example of a
turn below a stored flop. It is safe because the other player may take what
each hand was worth in the stored solution instead of playing on. The new
strategy then cannot be exploited more than the stored one, up to a slack:
on a turn that is reached, twice the accuracy of the re-solve, which is at
most twice its target times the pot of the turn, and the error of the
stored numbers. With a loose target a safe re-solve can be more exploitable
than the stored solution. The method is the re-solving of Burch, Johanson
and Bowling (2014).

The method gives the strategy of one player at a time. The two strategies
of a safe re-solve are safe, and they need not be best responses to each
other. So a safe re-solve states two numbers: the accuracy of the re-solve
in its own game, and the [exploitability](#exploitability) of the two
strategies against each other from the ranges, which can be much larger.

A safe re-solve is only as good as the stored solution that it starts
from. Below a line that the stored strategy takes with one player and never
with the other, the solver has learned nothing, and a safe re-solve would
hand the stored strategy back. Such a line is not covered.

## Situation

What a [pack](#pack) covers: the ranges of the two players, the pot, the
stack behind, the rake and the betting tree at the start of the flop. A
situation stands for a line before the flop, for example "the button raises
and the big blind calls with 100 big blinds".

## Solve from ranges

A [live solve](#live-solve) of the turn that starts from the hands with
which the stored strategy brings both players to the turn, and from nothing
else. Its strategy is a best reply to these ranges as they are. Nothing
bounds how much it can be exploited by a player who plays the flop in
another way than the stored strategy. A [safe re-solve](#safe-re-solve) has
such a bound.

## Suit isomorphism

Two boards or hands are isomorphic when a renaming of suits turns one into
the other. They are solved and stored once, in their canonical form. See
[canonical flop](#canonical-flop).

## Values at the start of the turn

What every hand of both players is worth when the turn card is dealt, after
a line of the flop and for every turn card: the value of a
[best response](#best-response) against the stored strategy of the other
player. A [safe re-solve](#safe-re-solve) of the turn needs them. A
[pack](#pack) holds them only if its [job](#job) asks for them with the
setting `pack.turn_values`, because they make a pack many times larger.
