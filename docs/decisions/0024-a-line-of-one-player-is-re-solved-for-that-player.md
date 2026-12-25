---
status: proposed
date: 2026-12-25
---

# A line that one player never takes is re-solved safely for the other player

## Context and problem statement

[Record 0020](0020-values-for-safe-re-solving-are-a-setting-of-the-job.md)
made a live solve of the turn a safe re-solve when the pack holds the
values at the start of the turn. It left one case open. The stored strategy
can take a line of the flop with one player and never with the other: a bet
after a check that no hand makes, or a call that no hand makes. The pack
then has a range for one player on that line and none for the other, and
the turn was not covered
([issue 186](https://github.com/brmnl/reisko/issues/186)).

The method of [record 0011](0011-values-for-safe-re-solving.md) gives the
strategy of one player at a time. The re-solve of a player needs the range
of that player and the stored values of the other. The pack holds both on
such a line: a value is a best response value against the stored strategy
of the first player, and it does not depend on how often the hand itself
takes the line.

The questions are what is solved, what the result says about itself, and
what it answers.

## Considered options

- Leave the line not covered.
- Re-solve the player who takes the line, and answer for that player only.
- Re-solve that player, and answer for the other player from the game of
  the re-solve as well.
- Give the other player a range, for example the range of the job, and
  solve from the ranges.

## Decision outcome

Chosen option: re-solve the player who takes the line, and answer for that
player only.

The third option has nothing to weight an answer with. The strategy of the
player with the stored values in the game of a re-solve is not a result of
the method. The fourth option invents a range, and a solve from ranges has
no bound.

### The solve

- On a pack with the values, a line that the stored strategy takes with
  exactly one player gives a safe re-solve of that player. It is the one
  solve that the re-solve of both players of record 0020 makes for this
  player: the same game, the same steps and the same checks. Where both
  get the same cards, the two reports are the same in every bit.
- A solve from ranges and a solve with locks need both ranges. For them
  the line stays not covered, with the reason `unreached`. So does a line
  that neither player takes.
- The solve holds one game. The limits of a live solve apply to it: the
  memory limit, the iteration limit and the stop of the caller.
- No result of another solve changes.

### What the result states

- The kind of the reference is a kind of its own:
  `ReferenceKind::SafeResolveOfOnePlayer` in the library and
  `safe_resolve_of_one_player` in the results of `evaluate`. A reader that
  knows the kind `safe_resolve` only cannot take the numbers of one for
  those of the other. The result names the player that it covers.
- A decision of the other player is not covered, with the reason
  `unreached_by_one_player`. The result lists no hands for that player.
- The result states the accuracy of its one solve. It states no
  exploitability: the other player has no range, so there is no game from
  the ranges. In the results of `evaluate` the field
  `exploitability_share` is `null`.
- The frequencies are the result. The values are those of the game of the
  re-solve: the value of an action is the value against the hands with
  which the other player plays on there in place of taking the stored
  value. The result states how much of the range of the other player
  these hands are, as `plays_on_share`.

### The guarantee

It is the guarantee of record 0020 for the player that the solve covers,
with the same slack. Played after the stored strategy of the flop, the
re-solved strategy gives the other player what the stored solution gave,
and at most twice the accuracy of the re-solve and the error of the stored
numbers on top.

The reasoning of record 0020 does not use the range with which the other
player comes to the turn. In the game of the re-solve the other player
holds every hand of the range of the job. So the bound holds against a
best response that plays the flop in any way, also one that takes the line
with hands that the stored strategy never takes it with.

What the guarantee does not say:

- It compares with the stored solution and with nothing else. The
  re-solve is not worse than the stored strategy on that line, up to the
  slack. It need not be better.
- The strategy is not a best reply to the hands with which a player in
  fact takes the line. It does not try to win the most from a player who
  takes the line by mistake.

### Measured

The job is that of record 0020: the ranges `QQ, AJs, 98s` and `TT, AQs` on
`Ks7s4s`, a pot of 100, stacks of 150 and one bet of three quarters of the
pot on every street. Its packs have no line of one player. So each test
pack is the pack of the job with one change: at one decision of the flop a
player takes one action with every hand. The stored strategy of the other
player and the values are those of the job, so the solution that the
guarantee compares with is the solution of the job.

All 49 turns of the line were replaced by safe re-solves of one player.
The numbers are what the other player wins more than against the stored
solution, in chips, with an exact best response in the whole game of the
flop. A negative number is a strategy that is less exploitable than the
stored one.

| Stored solution of the flop | Target of the solves of the turn | Check, bet, call: out of position | Bet, call: in position | Check, check: in position | Bet, call: out of position |
|---|---|---|---|---|---|
| 40 iterations, exploitability 1.18 chips | 0.3 percent | 0.000 | 0.000 | +0.268 | +0.215 |
| 40 iterations, exploitability 1.18 chips | 0.002 percent | 0.000 | 0.000 | -0.052 | -0.126 |
| Default target of a job, exploitability 0.22 chips | 0.3 percent | 0.000 | +0.118 | +0.319 | +0.400 |
| Default target of a job, exploitability 0.22 chips | 0.002 percent | 0.000 | -0.001 | -0.004 | -0.004 |

The column names the line and the player that the solve covers. The slack
at 0.3 percent is about 0.6 chips after two checks and about 1.5 chips
after a bet and a call.

What the numbers say:

- Every change is within the slack. At the default target the re-solve
  can lose to the stored solution, as in record 0020. At 0.002 percent it
  never did.
- A change of 0.000 is a line that the best response of the other player
  does not take, against the stored strategy or against the re-solved one.
- On single turns the bound is tested at 0.002 percent, where it is below
  0.001 chips. The same solve without the stored values, in which the
  other player plays the turn with every hand of the job, lost 0.01 to 0.1
  chips to the stored solution on six of seven turns.

The share of the range of the other player that plays on was below one
percent on this many of the 49 turns:

| Stored solution of the flop | Target of the solves of the turn | Check, bet, call | Bet, call: in position | Check, check | Bet, call: out of position |
|---|---|---|---|---|---|
| 40 iterations | 0.3 percent | 0 | 0 | 6 | 0 |
| 40 iterations | 0.002 percent | 49 | 32 | 49 | 45 |
| Default target of a job | 0.3 percent | 0 | 0 | 0 | 0 |
| Default target of a job | 0.002 percent | 48 | 20 | 42 | 44 |

A solve starts with every hand playing on half the time. A stored solution
that is not exact gives the hands of the other player more than they can
win against the re-solved strategy, so with every iteration more of them
take the stored value. With a tight target the values of an answer rest on
few hands. With a loose target they rest on hands that the solve was still
sorting out. On the one turn that was looked at, actions that a hand
mixes differed in value by more than one chip, as they did in the re-solve
of both players.

One job of another kind was solved without a change of its pack: `QQ-JJ,
66-55` against `AA, AKs, KQs` on `Ks7d4c`, at the default target. Its
solution never calls a bet after a check. The three turns that were tested
gave a safe re-solve of the player in position, with a change of 0.

Memory, on the turn `2h` after a check, a bet and a call of a job with 15
and 20 hands: 27,880 bytes for the re-solve of one player, and 83,240
bytes for the three games of a re-solve of both.

The numbers do not depend on the machine. The tests
`the_change_over_all_turns_of_a_line_of_one_player_is_as_recorded`,
`a_safe_re_solve_of_one_player_is_not_more_exploitable_after_the_stored_flop_strategy`
and `a_safe_re_solve_of_one_player_keeps_the_limits_of_its_options` of the
crate `reisko-study` pin them.

### Versions

The schema number of the results stays 1, as
[record 0013](0013-formats-of-the-command-line-tool.md) allows:

- `evaluation.reference.kind` has the new value
  `safe_resolve_of_one_player`. The reference said that a later version
  can add kinds.
- `evaluation.reference` has the new field `plays_on_share`. It is `null`
  for every other kind.
- The reason `unreached_by_one_player` names the same fact as before: the
  stored strategy never takes the line with one player. It is now the
  answer for a decision of that player, and no longer for the whole turn.

### Consequences

- Good: a line that the other player never takes has a strategy with the
  bound of a safe re-solve. It is the line on which a player meets an
  action that the solution does not make.
- Good: no answer claims more than it has. The kind, the covered player,
  the missing exploitability and the share of the hands that play on are
  all stated.
- Good: the solve is one of the three games of a re-solve of both players,
  with a third of the memory in the case that was measured.
- Bad: the values of an answer and the loss of a selected action say
  little. They are values against the hands that play on in the game of
  the re-solve, which are few with a tight target and not settled with a
  loose one. A later version can state values against another range, for
  example every hand of the job, or none.
- Bad: the other player has no answer on such a line.
- Bad: the guarantee is only as good as the stored solution on that line.
