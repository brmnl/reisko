---
status: accepted
date: 2026-12-23
---

# Packs store flop decisions; turn and river are re-solved live

## Context and problem statement

Storing the strategy for every flop, turn and river decision of a situation
takes far more space than a small server can hold. A library for all heads-up
situations at one stack depth should fit in a few GB.

## Considered options

- Store all streets.
- Store flop decisions only and re-solve the turn and river on demand.

## Decision outcome

Packs store flop decisions only. The turn-and-river subgame is re-solved on
demand from the stored flop solution. The stored strategy defines both players'
ranges at the turn. Re-solving uses a published safe subgame-solving method, so
a re-solved subgame cannot be exploited more than the stored flop strategy
allows.

Each live solve has a time limit, a memory limit and an iteration limit, can be
canceled, and uses one thread by default.

### Consequences

- Good: storage stays within a few GB per stack depth.
- Good: a solve is identified by the library version, the line taken and the
  cards, so results are reproducible and can be cached.
- Bad: a turn or river lookup costs CPU time, about one to five seconds on one
  core, instead of a file read.
- Bad: packs must store what safe re-solving needs. That data and its storage
  cost are measured before the storage format is fixed.
