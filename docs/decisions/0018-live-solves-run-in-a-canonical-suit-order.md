---
status: accepted
date: 2026-12-24
---

# Live solves run in a canonical order of the suits

## Context and problem statement

Suits have no strength. A spot of the turn and the same spot with its suits
renamed are the same game, and a user expects the same answer for both.

A live solve did not give it. On one pack, the turn decision of `AsKs` on
`4c7dAh` with the turn `2s` had a check frequency of 0.7666. The same spot
with its suits renamed, `KcAc` on `As7h4d` with the turn `2c`, had 0.7920.
The ranges of the two solves were the same under the renaming. The solver
adds its numbers in the order of the cards. A renaming changes that order,
the sums differ in their last bit, and the difference grows over the
iterations. Both results were within their stated exploitability, so neither
was wrong.

The lookups on the flop do not have this property, because a pack is read
through the canonical form of the flop. A cache of live solves is affected
too. Keyed by the actual cards, it holds the same spot up to 24 times. Keyed
by a canonical form, it returns an answer that a fresh solve of the actual
cards does not reproduce.

## Considered options

- Leave the solves as they are, and document that a renamed spot gives
  another answer of the same accuracy.
- Make the sums of the solver independent of the order of the hands. That
  changes the inner loop of the solver.
- Solve every live solve in one form of its spot, which is the same for all
  renamings of the suits, and rename the cards where they enter and leave.

## Decision outcome

Chosen option: a live solve of the turn and the river runs in a canonical
order of the suits.

- The canonical form of a spot is chosen among the 24 renamings of the suits.
  It is the one with the smallest flop, as a set of cards in ascending order.
  Then the turn card decides, then the range of the player out of position,
  then the range of the player in position, and then the locks. A range is
  compared as the sorted list of its hands with their weights, and a lock by
  its river card and its listed hands with their frequencies.
- The board decides when it tells all suits apart. The ranges and the locks
  decide between suits that the board does not tell apart: suits that are not
  on the board, or the suits of two flop cards of one rank.
- The solver gets the canonical form: the flop in ascending order, the turn
  card, and the hands in ascending order. If several renamings give the
  canonical form, they give the solver the same input.
- A solve with locks still does not use the symmetry of suits inside the
  solver. It is solved in the canonical form, and the cards of its locks are
  renamed with the board.
- Every function of `TurnSolve` takes and returns the actual cards: the hand
  and the river card of an evaluation, the river card and the hands of a
  range view, the hands with their weights, and the cards of a lock. The
  strategy player does the same.
- If a renaming of the suits keeps the spot, several hands and river cards
  are in the same situation. An evaluation and a range view read their
  numbers at one of them, the same one for all. So these hands have the same
  numbers also where the solver has solved them one by one, as it does with
  locks.
- The hands of a live solve and the rows of its range views are in the order
  in which the solver holds the hands. A spot and its renaming then hold the
  same numbers in the same order, and sums over the rows give the same bits.

### Consequences

- Good: a spot and the same spot with its suits renamed give the same bits,
  for every renaming of the four suits: the report, the weights, the
  frequencies and the values. Tests solve all 24 renamings of spots with and
  without locks and compare them.
- Good: a cache can be keyed by the canonical form or by the actual cards.
  Both give what a fresh solve gives.
- Good: the solver and its inner loop are unchanged, and there is no new
  dependency.
- Bad: `TurnSolve::solver()` works in the renamed cards. Its board, its hands
  and the river cards that it is asked for are not the actual cards. A
  caller translates with `to_solved`, `to_actual`, `hand_to_solved` and
  `hand_to_actual` of `TurnSolve`. This changes the meaning of a public
  function. The crate was not published before the change.
- Bad: the hands and the rows of a live solve are no longer in the order of
  the actual cards.
- Bad: a live solve of a spot that is not in its canonical form differs in
  its last bits from the same solve before this decision.
- Bad: setting up a live solve renames and sorts both ranges once for every
  renaming that gives the smallest board, which is at most 24 times.
- The same bits need the same input. The ranges at the turn are read from
  the pack through the canonical form of the flop. If a renaming keeps a
  flop, the pack has to hold the same numbers for the hands that the
  renaming maps to each other. The solver gives such hands the same
  strategy, and the tests cover flops with such renamings. A pack from
  another source may not have this property.
