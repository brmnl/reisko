---
status: accepted
date: 2026-12-26
---

# A line that the stored strategy takes with one player stays not covered

## Context and problem statement

[Record 0020](0020-values-for-safe-re-solving-are-a-setting-of-the-job.md)
made a live solve of the turn a safe re-solve when the pack holds the
values at the start of the turn. It left one case open. The stored strategy
can take a line of the flop with one player and never with the other: a bet
after a check that no hand makes, or a call that no hand makes. The pack
then has a range for one player on that line and none for the other. The
turn is not covered, with the reason `unreached_by_one_player`, and record
0020 called a re-solve of the one player "not built yet".

The pack holds what that re-solve needs: the range of the player who takes
the line, and the stored values of the other player. A value is a best
response value against the stored strategy of the first player, so it does
not depend on how often the hand itself takes the line.
[Issue 186](https://github.com/brmnl/reisko/issues/186) asked for the
re-solve, and
[pull request 209](https://github.com/brmnl/reisko/pull/209) built it. It
was not merged. The question is what the tool answers on such a line.

## Considered options

- Keep the answer "not covered".
- A safe re-solve of the one player who takes the line.
- The same re-solve with a warning on every answer.
- A solve from an assumed range of the other player, for example every
  hand of the range of the job.

## Decision outcome

Chosen option: keep the answer "not covered". The reason keeps its name,
`unreached_by_one_player`, and no result changes.

A safe re-solve of the one player has no use on the lines that it is for.
On a line that a solution itself takes with one player, the solver has
learned nothing below the line. The stored strategy there is the uniform
one: every action with the same frequency. The stored values of the other
player are best response values against that uniform play. A re-solve
starts with the uniform strategy, which meets these values at once. So the
re-solve ends at its first check and hands the uniform strategy back as a
safe re-solve that reached its target. Its guarantee, not to be worse than
the stored strategy, holds and says nothing.

The other options:

- A warning does not help. The answer would still be the uniform strategy
  under the name of a safe re-solve, on every turn of such a line. An
  answer that always needs the warning is not an answer.
- A solve from an assumed range of the other player gives a real strategy.
  It has no guarantee, and its range is made up: the stored solution says
  nothing about the hands with which a player takes a line that it never
  takes. It is not planned.

### Measured

One job, with a pack that is not changed: the ranges `QQ-JJ, 66-55` and
`AA, AKs, KQs` on `Ks7d4c`, a pot of 100, stacks of 150, one bet of three
quarters of the pot on every street, the default target of a job and
values of 16 bits. After a check the player in position bets with each of
its 12 hands at times, and the player out of position calls with none of
its 24. So the line of a check, a bet and a call has the range of the
player in position only.

- All 49 turns of the line are not covered, with the reason
  `unreached_by_one_player`.
- Below the line, the solution of the job is uniform at every decision of
  the turn and the river, on every board and for every hand: 52,452 of
  52,452 answers of the player in position, of which 564 are on the turn,
  and 104,904 of 104,904 of the other player. Below the line of two
  checks, which both players take, fewer than half of the answers of
  either player are uniform.
- A safe re-solve of the player in position, built from what the pack
  holds, ended after 10 iterations on all 49 turns, at its first check,
  with its target reached. Its strategy at the decision of the turn was
  uniform for 564 of 564 hands.
- What the other player wins with a best response, holding every hand of
  the job, in chips of a pot of 250:

| Turn | Against the re-solved strategy | Against the uniform strategy | Against a solution of the game from these ranges |
|---|---|---|---|
| `2h` | 48.22 | 48.22 | below 0.1 |
| `Qc` | 79.25 | 79.25 | 39.0 |

The numbers do not depend on the machine. The tests
`a_line_that_a_solution_takes_with_one_player_is_not_learned_below_and_stays_not_covered`
and
`a_safe_re_solve_of_the_one_player_would_hand_the_unlearned_strategy_back`
of the crate `reisko-study` pin them.

Issue 186 has more: two more jobs with the same result, and a tighter
target of the re-solve, which helped on some turns and not on others.

### Consequences

- Good: no answer carries the name of a safe re-solve for a strategy that
  the solver never learned.
- Good: nothing changes for a reader of results. The reason
  `unreached_by_one_player` says what it said, and the texts now say why
  the case is not solved.
- Bad: a player who meets an action that the stored solution never takes
  gets no answer on the turn. That is the spot that issue 186 was about.
- Bad: the values of such a line take room in a pack and are not used by
  a live solve.
- A solver that learns below the lines that it does not take would change
  this. It would be a change of the solver and of every stored result, and
  it is not part of this decision.
