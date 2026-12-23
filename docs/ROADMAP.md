# Roadmap

The roadmap follows the build order in the
[product requirements document](PRD.md#21-build-order). Each step is a GitHub
milestone that ends in a shippable state. A milestone is planned in detail when
the previous one is complete.

## 1. Project setup

Repository files, the Cargo workspace and toolchain, continuous integration,
decision records and this roadmap.

Milestone: [Project setup](https://github.com/brmnl/reisko/milestone/1)

## 2. Cards, evaluator and ranges

`reisko-cards`, `reisko-eval` and `reisko-ranges`: cards, deck with seeded
shuffles, the hand evaluator with its exhaustive check, equity, range notation
and suit isomorphism.

## 3. Push/fold

`reisko-pushfold`: all-in or fold equilibria for 2 to 9 players with chip EV
and ICM, and their equilibrium checks.

## 4. Game tree and CFR

`reisko-tree` and `reisko-cfr`: the game-tree builder, the CFR engine and the
exact best response, validated on closed-form games.

## 5. Postflop solver

`reisko-postflop`: heads-up river, then turn, then flop subgames, with
benchmarks on ordinary hardware.

## 6. Storage and library tool

`reisko-store`, `reisko-reader` and the library commands: the pack format, and
the generation of one situation end to end with verification.

## 7. Live subgame solving

Turn and river re-solves from stored flop solutions, with budgets and caching.

## 8. Position values and preflop solver

`reisko-values` and `reisko-preflop`: library leaves, ICM, and the iteration
between preflop and postflop solutions.

## 9. Study API

`reisko-study`: the spot sampler, range views, reports across flops and node
locking.

## 10. Strategy player

`reisko-player`: the strategy player, bet-size translation and style profiles.

## 11. First public release

Documentation, examples and published benchmarks.
