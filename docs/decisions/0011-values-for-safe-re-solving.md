---
status: accepted
date: 2026-12-23
---

# Packs can hold the values that safe re-solving of the turn needs

## Context and problem statement

Record 0004 says that packs store flop decisions and that the turn and river
are re-solved on demand with a safe method. It left open what a pack must
store for that and what it costs. This record states the method, the data and
the measured cost.

## The method and what it needs

The method is the re-solving of Burch, Johanson and Bowling, "Solving
Imperfect Information Games Using Decomposition" (2014). To re-solve a turn
subgame for one player, the subgame gets one more decision at its start: for
each of their hands, the other player first chooses between ending the hand
for a fixed value and playing the subgame. The fixed value of a hand is the
best response value that this hand had at this point under the stored
solution. The strategy that the re-solve finds for the first player, played
after the stored flop strategy, cannot be exploited more than the stored
solution.

A re-solve for one player therefore needs:

- the range of that player at the start of the turn subgame, which follows
  from the stored flop strategy;
- the best response value of every hand of the other player at the start of
  the turn subgame.

Applications ask for the decisions of both players, so the values of both
players are needed: for every flop line that reaches the turn, for every turn
card, one value per hand.

The solver returns these values: `Solver::best_response_hand_values_at` for a
node, a board and a player.

## Measured cost

The numbers are for one situation, the big blind against the button with 437
and 527 hands, over all 1,755 canonical flops. A flop has 36.0 turn cards on
average after suit isomorphism: 49 on a rainbow flop of three ranks, 36 on a
two-tone flop, 23 on a monotone flop. "Flop decisions" counts one action
frequency and one action value per action and hand.

| Tree | Flop lines to the turn | Flop decisions, 8 and 16 bits | Values for re-solving, 8 and 16 bits |
|---|---|---|---|
| Two sizes and all-in, no raises | 5 | 34 MB and 68 MB | 0.30 GB and 0.61 GB |
| Default tree with one raise | 13 | 95 MB and 190 MB | 0.79 GB and 1.58 GB |
| Default tree, three raises | 39 | 0.35 GB and 0.70 GB | 2.4 GB and 4.75 GB |

The values for safe re-solving take seven to nine times as much as the flop
decisions. The sizes count the hands of the ranges. Version 1 of the pack
format stores all 1,176 hands that fit a flop, which is more. Compression is
not measured yet.

## Considered options

- Store the values in every pack.
- Store no values and re-solve from the ranges alone, without the guarantee.
- Store no values and recompute them when needed by solving the flop again.
- Let a pack hold the values as a block kind of its own, and let the job
  decide whether to write them.

## Decision outcome

A pack can hold the values as a block kind of its own: for one flop line, the
best response value of every hand of one player for every turn card,
quantized like action values. The container of record 0010 needs no change
for it.

Whether a library carries the values is a setting of the job that generates
it, recorded in the manifest. The live solver states for every answer whether
it was re-solved with the values or from the ranges alone. The default of the
setting is an open decision of the maintainer, because the PRD asks both for
the guarantee and for a library of a few GB.

Solving the flop again on demand is ruled out: it takes minutes, and a
re-solve has seconds.

### Consequences

- Good: the format does not force the cost on every library, and a pack says
  what it holds.
- Good: the data for the guarantee of the PRD is defined and can be
  generated.
- Bad: a library with the values is several times larger. With the default
  tree it exceeds a few GB for a single situation.
- Bad: a library without the values gives re-solved strategies without a
  bound on their exploitability.
