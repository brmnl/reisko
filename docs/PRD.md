# Product Requirements Document

## Reisko GTO Solver

An open-source No-Limit Hold'em solver library written in Rust. Full name **Reisko GTO Solver**, short name **Reisko GTO**; repository `reisko`; crates `reisko` (umbrella) and `reisko-*`; command `reisko`.

**Version:** 0.6
**Date:** 23 December 2026
**Status:** Draft. The license is decided (Apache-2.0). Data publication and the contribution policy are open (§19). Decisions are recorded in [decisions/](decisions/README.md).

---

## 1. Summary

An open-source Rust library and command-line toolset that computes and serves No-Limit Texas Hold'em strategies for training and study applications. It solves exactly where the game allows it, measures how close every other solution is to equilibrium, and stores results compactly enough that an application can serve them from a small server.

The project fills a gap: the free solvers available today are either copyleft (which blocks their use inside commercial applications), unmaintained, desktop-only study tools with their own interface, or dependent on GPUs and neural networks. There is no maintained, permissively usable, CPU-only solver library designed to be embedded in an application and to produce a compact strategy library.

### Goals

1. Correct results with measured accuracy: every solution states how far it is from equilibrium, computed by an exact best response.
2. Runs on ordinary hardware: generation on any multi-core machine, serving and small live solves on a single CPU core of a small server.
3. Compact storage: a full heads-up flop library for one stack depth fits in a few GB.
4. Embeddable: a pure library with no I/O in its core, deterministic results, and a small reader for applications that only look up stored data.
5. Self-validating: closed-form games, brute-force references and property tests are part of the project, not an afterthought.

### Non-goals

- A graphical study application. The project ships a library and command-line tools; interfaces are built by the applications that use it.
- Real-time assistance during live play. No features for reading poker clients, screen capture, overlays or automated play (§14).
- Multiway postflop solving (three or more players after the flop).
- Neural networks, GPUs or machine-learning dependencies in the core (an optional network add-on can come later, §13).
- Other poker variants (Pot-Limit Omaha, short deck, limit games).

---

## 2. Users

| User | Need |
|---|---|
| Developers of training applications | Grade players' decisions against a reference with stated accuracy; serve strategies from a small server; solve small spots live without blocking their application |
| Players and coaches who code | Generate and inspect strategies for chosen situations from the command line |
| Researchers and students | A clean, tested implementation of CFR-family algorithms and exploitability for No-Limit Hold'em |

---

## 3. Functional scope overview

| Area | Content |
|---|---|
| Cards core | Cards, deck with seeded shuffles, hand evaluator, equity, ranges, combinatorics, suit isomorphism |
| Push/fold solver | All-in or fold equilibria, heads-up to 9 players, chip EV and ICM |
| Postflop solver | Heads-up flop, turn and river subgames for given ranges, configurable bet trees and rake |
| Preflop solver | 2, 6 and 9 players, configurable sizings, leaf values from stored postflop solutions |
| Library tool | Batch generation of strategy libraries, resumable, with a compact indexed storage format |
| Live subgame solving | Small turn and river re-solves from stored flop solutions within strict time and memory budgets |
| Evaluation API | Action values, frequencies and EV loss for a hand at a decision point, with accuracy metadata |
| Study and training API | Spot sampler for drills, range views, reports across all flops, node locking |
| Strategy player | Plays from the reference strategy, with documented style profiles, for training opponents |
| Position values | One interface for "what is this position worth", so value sources can be swapped (stored library, estimate, optionally a trained network later) |
| Validation | Exploitability, closed-form games, brute-force references, property tests, benchmarks |

---

## 4. Cards core

- Card, rank, suit and a 52-card deck. Seeded, reproducible shuffles (a documented, stable algorithm whose output is pinned by snapshot tests, so stored deals replay identically across versions) and a secure shuffle from the operating system's randomness.
- Hand evaluator for 5, 6 and 7 cards: ranks every hand, compares ties and kickers correctly. Validated exhaustively against all 2,598,960 five-card hands and an independent brute-force oracle.
- Equity: exact enumeration and seeded Monte Carlo for hand against hand, hand against weighted range and range against range, also for three to nine hands or ranges at once, on any board, with stated standard error for sampled results.
- Ranges: standard notation (`AKs`, `TT+`, `A2s-A5s`, weights), the 13 by 13 matrix, the 1,326 combinations, card removal and blockers.
- Suit isomorphism: canonical boards and hands (the 1,755 strategically distinct flops), used by every solver and by the storage format.

---

## 5. Push/fold solver

- Games where every decision is all-in or fold: heads-up to 9 players, any stack per seat, blinds and antes.
- Chip EV and tournament payouts through ICM (Malmuth-Harville), with any payout structure.
- Fast enough to solve an arbitrary stack configuration on demand (target: under one second for heads-up and three-handed on one core) and to precompute tables for common configurations.
- Heads-up results are a proven equilibrium (exploitability reported, near zero). For three or more players, where equilibria are not unique and convergence is not guaranteed, every result reports each player's maximum gain from deviating.
- Reference type: exact for heads-up; measured for multiway.

---

## 6. Postflop solver

- Heads-up subgames starting on the flop, turn or river, for given ranges (weighted), pot, effective stacks and board.
- Configurable bet trees: sizes as fractions of the pot per street and per position, raise sizes, raise caps, an all-in threshold, donk bets on or off. Default: two sizes plus all-in per decision, enough to compare sizes, since each further size multiplies computing and storage for little accuracy (published figures: 0.01 to 0.05 big blinds per decision). Whoever generates data chooses the sizes in the job file.
- Rake: a percentage with a cap, and a "no flop, no drop" rule where relevant.
- Algorithm: Discounted CFR (or a better published variant) with vectorized evaluation over all hands, suit isomorphism and multithreading.
- Stops at a target exploitability or an iteration or time limit; always reports the reached exploitability, computed by an exact best response. The target is a setting: default 0.3% of the pot for stored data (the level of the leading commercial libraries) and 0.5% for live solves, so they finish within their time budget.
- Simplified strategies as a setting: a version restricted to one size per decision and/or pure actions (no mixed frequencies), easier to learn from; each simplified version reports its accuracy loss against the full solution.
- Reports the memory that the stored values of a tree need before building it, and refuses a tree that needs more than a configured limit. The limit counts the stored values only. The working memory of a solve comes on top, and the [benchmarks](BENCHMARKS.md) state its size (decision record 0026).
- Deterministic: the same input and settings give the same output on any machine.
- Speed and memory targets refer to a reference game and to stated hardware (§15): a river subgame in under a second, a turn-and-river subgame as a live solve sees it in a few seconds on one core within 512 MB, and a flop subgame in about a minute within 2 GB. The [benchmarks](BENCHMARKS.md) define the game and state what is measured.

---

## 7. Preflop solver

- 2, 6 and 9 players; blinds, antes, straddles, rake; configurable open, 3-bet and 4-bet sizes per position; limping on or off; all-in at any point. Bounty tournaments (PKO) are out of scope.
- Works on the 169 starting-hand classes, with card-removal effects accounted for.
- Leaf values when the flop is reached:
  - Heads-up flops: values from stored postflop solutions (the library, §8), averaged over all 1,755 flops weighted by frequency. Because those solutions depend on the preflop ranges, preflop and postflop are iterated until the ranges stop changing. A round may use a sample of the flops, and the result then states the sampling error ([decision record 0022](decisions/0022-iteration-of-preflop-and-postflop.md)).
  - Flops seen by three or more players: a documented, deliberately simple estimate (showdown equity with stated adjustments), clearly labeled as a model. The showdown equity of three or more players is sampled with a seed, and the documentation states the sampling error ([decision record 0027](decisions/0027-sampled-showdown-equities-for-three-or-more-players.md)). The stated adjustment for the betting after the flop is a line through the equal share of the pot: a hand class above it gets more than its showdown equity, a class below it gets less, and a later seat gets a little more than an earlier one. In a game of three or more players every flop is valued this way, also a flop of two players after a fold, so that one game is valued by one rule. The line is fitted to solved heads-up flops. Its use for three or more players is an extrapolation that the project cannot check, because it has no solver for them ([decision record 0028](decisions/0028-a-line-through-the-equal-share-for-games-of-three-or-more-players.md)).
- Output per decision point: action frequencies and values per hand class, plus the measured exploitability within the model and a label stating which leaves were solved and which were modeled.
- Tournaments: preflop at deeper stacks with ICM, the chip values at the leaves converted to prize equity, labeled as such.
- Short stacks hand over to the push/fold solver where all-in or fold is the whole game.

---

## 8. Library tool and storage format

### Generation

- Job files describe what to solve: situations (a situation is a preflop line, for example "button raises, big blind calls, 100 big blinds, rake X"), bet trees, rake, stack depth and target accuracy. Every setting has a documented default and can be changed per job; the values used are recorded in each pack's manifest. The same job file always gives the same result.
- Job files are validated before anything runs: impossible trees, contradictory settings and jobs that exceed the memory limit are rejected with a clear message.
- `generate` reports progress, the accuracy reached so far and the remaining time.
- Each finished flop is validated (exploitability reached, strategies sum to one) and saved at once.
- Commands:

| Command | Purpose |
|---|---|
| `estimate` | Predict time, memory and storage of a job on the current machine before it runs |
| `generate` | Run a job using every core |
| `resume` | Continue a stopped or crashed job where it left off, also on another machine |
| `split`, `merge` | Divide a job across machines and combine the parts, with checks |
| `iterate` | Solve preflop and the flops of its lines in turn, with a pack for every line and round, until the ranges stop changing |
| `verify` | Recompute accuracy on a sample, check hashes and manifests, reject broken or inaccurate parts |
| `inspect` | Show any decision point, range or report from a pack |
| `diff` | Compare two versions of a pack |
| `coverage` | List which situations and flops are solved and which are missing |
| `bench` | Measure speed and memory on the current machine |
| `solve` | Solve a single spot (push/fold, preflop or postflop) and print the result as JSON |

### Storage

- Data is organized in **packs**: one pack per situation, immutable, with its own manifest. New situations are added as new packs next to existing ones; nothing is regenerated. A library is a set of packs plus an index.
- Stores flop decisions only; turn and river are re-solved live (§9). This keeps a library for all heads-up situations at one stack depth to a few GB. A job can ask for the values that a safe re-solve needs as well. They are off by default, because they make a pack ten times larger and more (decision record 0020).
- Per decision point and hand: the action frequencies and action values, quantized (8 or 16 bits with documented error bounds) and compressed, using suit isomorphism.
- Indexed for direct lookup of a single decision point without reading a whole file; read with positioned reads of the block that a lookup needs, safe for many threads reading at once. Files are not mapped into memory, because that needs `unsafe` code (decision record 0017).
- Every pack carries a manifest: format version, solver version, all settings (tree, rake, stacks, target accuracy), the reached exploitability per flop, the generation date, content hashes, and the data's license and origin (who generated it, with which job file). Packs are immutable; a new run is a new version, so results computed from an older version stay reproducible.
- A small reader crate with minimal dependencies lets applications serve lookups without the solver itself.

---

## 9. Live subgame solving

- Re-solves the turn-and-river subgame from a stored flop solution: the stored strategy defines both players' ranges at the turn, and the small remaining game is solved on demand.
- Re-solving is safe when the pack carries the values for it: it then uses a published safe subgame-solving method (the opponent's values from the full solution act as constraints), so a re-solved turn or river cannot be exploited more than the stored flop strategy allows, up to a slack of twice the target of the re-solve times the pot of the turn, and the error of the stored numbers. With a loose target the re-solve can be more exploitable than the stored solution (decision record 0020 has measured numbers). The values are a setting of the job that is off by default, and the manifest states whether a pack carries them (decision records 0011 and 0020). Without them the turn is solved from the ranges alone, without this guarantee.
- Every answer of a live solve states its kind: a safe re-solve, a solve from ranges, or a solve with locked decisions.
- A line of the flop that the stored strategy takes with one player and never with the other is not covered. The pack holds no range of the other player there, and the stored strategy below such a line is not learned, so a safe re-solve of the one player would only hand it back (decision record 0024).
- Strict budgets: a time limit, a memory limit and an iteration limit per solve; cancellation; one thread by default. The memory limit counts the stored values of the solve (decision record 0026).
- Results are reproducible and cacheable: a solve is identified by the library version, the line taken and the cards.
- Also solves a heads-up flop subgame on demand for situations a library does not contain, within its budgets, for applications that accept a slower answer.

---

## 10. Evaluation API

For a decision point and the acting player's hand, the library returns:

- every legal action in the tree with its value and its frequency in the reference strategy;
- the best action and the selected action's EV loss (best value minus selected value), in big blinds and as a share of the pot;
- the reference type (exact, solver equilibrium, model) and the accuracy metadata (reached exploitability, library version, settings);
- "not covered" when the situation is outside the stored or solvable scope, never a nearest-match guess presented as exact.

Actions that are not in the tree (for example a 4x preflop raise when the tree has 2.5x and 3x) are handled in one of three ways chosen by the application, and the result always says which: re-solved with the actual size within the live budgets; translated to a tree size with a documented method and labeled approximate; or "not covered".

The library also computes action values against fixed opponent strategies or ranges (a best response to a known strategy), so applications can evaluate decisions against declared opponent models where no equilibrium is available.

Verdict thresholds (what counts as a mistake) are the application's choice; the library supplies the numbers.

---

## 11. Study and training API

- **Spot sampler:** selects decision points and hands from a library by situation, street, position, board type (paired, monotone, connected, high card), action history and difficulty (how close the best actions' values are), with a seed, so applications can build reproducible drills.
- **Range views:** for any decision point, the frequency and value of every action for all 169 hand classes or 1,326 combinations, with filters by hand category (made hands, draws, air) and summaries per action.
- **Reports across flops:** aggregates over all 1,755 flops of a situation (how often each action is taken on which board types, average values), the standard study view of commercial tools.
- **Node locking:** fix one player's strategy at chosen decision points (exactly, or as frequencies spread over the range) and compute the best response or re-solve the rest, so applications can evaluate decisions against a declared opponent strategy.

## 12. Strategy player

- Chooses actions for a seat by the reference frequencies at the current decision point, seeded for reproducibility.
- Maps bet sizes that are not in the tree to tree sizes with a documented translation method, and re-solves the subgame when play leaves the tree, within the live solving budgets (§9).
- Style profiles: documented, parameterized deviations from the reference (looser or tighter ranges, more or less aggression, fewer bluffs), so applications can offer opponents with a recognizable style. Profiles use only the information available to the acting seat.
- Where no solved reference exists (three or more players after the flop), the player falls back to documented rules from the profile, clearly separated from the solved strategy.
- No code that connects to poker clients, reads screens or automates play (§14).

## 13. Position values

- One interface answers "what is this position worth for each hand" at the edge of the part being solved. The preflop solver, live subgame solving and depth-limited solves all use it.
- Implementations shipped: values from a stored library, and a documented simple estimate (showdown equity with stated adjustments): exact for two players, and sampled with a seed and a stated error for three or more. In a game of three or more players the estimate moves the showdown equity along a line that stands for the betting after the flop (§7).
- An optional implementation based on a trained neural network can be added later as a separate crate behind a feature flag, without changing the solvers. It is not part of the core and is never required.

## 14. Responsible use

- No integration with poker clients, no hand-history readers for live sessions, no screen capture, no overlays, no automated play.
- The documentation states that real-time assistance during play breaches the rules of virtually all poker sites and that the project is for study and training.
- The project cannot technically prevent misuse of an open-source solver; it avoids building anything whose main purpose is live use.

---

## 15. Non-functional requirements

### Technology

- Rust, stable toolchain, a stated minimum supported version. No `unsafe` code. Clippy and formatting clean; warnings are errors.
- Workspace of small crates (§20). Core crates are pure: no file, network or clock access; I/O lives in the command-line and storage crates.
- Dependencies under permissive licenses only, checked automatically; no copyleft dependencies.
- CPU only. Linux is the only officially supported and tested platform; macOS and Windows may work but are not tested, and contributions for them are welcome.

### Quality

- Every rule and algorithm has fixture tests; invariants (strategies sum to one, chip conservation, symmetry, reproducibility) have property tests.
- Accuracy proven by exact references: best-response exploitability for every solver; closed-form games (Kuhn poker, Leduc hold'em, half-street and river toy games with known solutions); brute-force evaluators for the hand evaluator and equity; heads-up push/fold against independently computed equilibria.
- A benchmark suite with published results on stated hardware: solve times, memory, storage sizes, lookup latency.
- Seeded randomness everywhere results must be reproducible; snapshot tests pin outputs that stored data depends on.

### Performance targets

The targets for postflop subgames refer to a reference game and to reference hardware ([decision record 0021](decisions/0021-speed-targets-refer-to-a-reference-game.md)).

- The reference game is defined in the [benchmarks](BENCHMARKS.md#the-reference-game): one hand of a single-raised pot of the button against the big blind at 100 big blinds, with a tree of two bet sizes, two raise sizes, the all-in and one raise per street. Its turn-and-river subgame is what a live solve sees: the pot, the stacks and the ranges after a bet and a call on the flop.
- The reference hardware is a low-power desktop processor with 4 cores and 16 GB of memory, the Intel N95 of the benchmarks. A faster machine does better.
- A target that the code does not reach yet is a goal. The table states what was measured on the reference hardware, while the machine ran other work: the postflop subgames on 2026-12-25, after an iteration got 32-bit working values and a solve predicted its checks ([decision record 0023](decisions/0023-iterations-compute-with-32-bits.md)), and the rest on 2026-12-24. The number of the same runs before these changes follows as "before". The [benchmarks](BENCHMARKS.md) have the conditions and the details.

| Operation | Target on the reference hardware | Measured |
|---|---|---|
| Library lookup of one decision point | under 1 ms | 23 to 33 microseconds: met |
| River subgame of the reference game, to 0.3% of the pot | under 1 s on one core | 0.05 s: met. Before: 0.10 s |
| Turn-and-river subgame of the reference game, to 0.5% of the pot, the accuracy of a live solve | goal: under 5 s on one core | 6.8 s of processor time and 7.4 s by the clock of the busy machine: a factor of 1.4 to 1.5 above the goal. Four threads took 3.7 to 6.1 s in nine runs, since they take the river cards from a shared queue, and 5.6 to 11.5 s without the queue in runs next to those. Before: 11.7 s and 12.4 s, a factor of 2.3 to 2.5 |
| The same subgame, memory | under 512 MB | 53 to 54 MB on one thread and 56 MB on four, as the peak of the process on 2026-12-26: met. Before the threads shared a queue: 50 MB |
| Flop subgame of the reference game without raises, to 0.3% of the pot | goal: about a minute on 4 cores | 1.6 minutes on four busy cores, with 4.8 minutes of processor time: a factor of 1.2 to 1.6 above the goal. Without the shared queue of the threads: 1.9 minutes in a run next to that one. Before: 4.2 minutes, with 7.7 minutes of processor time |
| The same subgame, memory | under 2 GB | 1.5 GB: met |
| Flop subgame of the reference game with its raise | no target on the reference hardware: it needs 15.4 GB | not run |
| Push/fold, heads-up or three-handed, one configuration | under 1 s | 5 ms to 0.8 s: met |
| Heads-up flop library for one situation (1,755 flops) | measured and published; a few days to weeks of core time | not measured with full ranges |
| Storage, all heads-up situations at one stack depth | a few GB | not measured |

### Versioning

- Semantic versioning for the crates. The storage format has its own version; readers support every published format version.
- Changes that alter results (algorithms, defaults) are called out in the changelog, since stored libraries depend on them.

---


## 16. Documentation and releases

- Documentation: API reference for every public crate, a specification of the storage format and the job file, worked examples (solve a spot, generate and verify a pack, look up a decision), and a glossary (exploitability, equilibrium, ICM, isomorphism).
- Releases follow semantic versioning with a changelog; a minimum supported Rust version is stated and tested.
- Every change runs the fast tests; long tests (exhaustive evaluator check, full convergence runs) run nightly and before every release.
- Benchmarks are run and published for every release on stated hardware.

## 17. Acceptance criteria

| Area | Done when |
|---|---|
| Cards core | The evaluator matches a brute-force oracle on all 2,598,960 five-card hands and on random 7-card samples; equity matches exact enumeration; seeded shuffles are pinned by snapshot tests |
| Push/fold | Heads-up results reach near-zero exploitability and match independently computed equilibria; ICM values match hand-calculated fixtures; multiway results report each player's gain from deviating |
| Postflop solver | Closed-form toy games are solved to their known answers; every solve reports exploitability by exact best response; results are identical across runs and machines |
| Preflop solver | The preflop and postflop iteration converges and reports its exploitability within the model; labels show which leaves were solved and which modeled |
| Library tool | A job can be stopped and resumed with the same result; split and merged parts equal a single run; `verify` rejects corrupted and inaccurate packs |
| Storage | Lookups return the stored values within the documented quantization error; packs stay immutable and readable by every later reader version |
| Live solving | Re-solves respect the time and memory budgets, can be canceled, are reproducible, state whether they are safe, and the safe method's guarantee is tested |
| Evaluation API | Values, frequencies and EV loss match the solver's output; off-tree actions are handled as configured and labeled |
| Study API, player | Sampling is reproducible with a seed; reports equal the sum of their flops; the strategy player's action frequencies match the reference within sampling error |
| Simplified strategies | Each reports its accuracy loss against the full solution |

## 18. Success measures

- Accuracy: stored packs reach their target exploitability (default 0.3% of the pot) on every flop.
- Speed and size: published benchmarks meet the targets in §15 for the reference game on the reference hardware.
- Correctness: no open defect that changes results in a released version.
- Usefulness: applications can grade, drill and run opponents from one library without other strategy sources.

## 19. Open decisions

1. License: decided. The project is licensed under Apache-2.0 ([decision record 0007](decisions/0007-apache-2-0-license.md)).
2. Whether generated libraries are published, and under which license.
3. Contribution policy (pull requests, issues, code of conduct) and how much support the maintainer offers.
4. Whether to accept donated compute for public libraries, and how donated results are verified.

---

## 20. Architecture

| Crate | Purpose | Depends on |
|---|---|---|
| `reisko` | Umbrella crate re-exporting the public API of the parts below | all library crates |
| `reisko-cards` | Card, deck, shuffles, canonical suits | nothing |
| `reisko-eval` | Hand evaluator, equity | `reisko-cards` |
| `reisko-ranges` | Range notation, weights, combinations, blockers | `reisko-cards` |
| `reisko-tree` | Game-tree description and builder (bet sizes, rake, stacks) | nothing |
| `reisko-cfr` | Generic CFR engine (Discounted CFR) for small games, best response, exploitability | nothing |
| `reisko-pushfold` | All-in or fold solver with chip EV and ICM | `reisko-eval`, `reisko-ranges` |
| `reisko-postflop` | Heads-up postflop solver on ranges and live subgame solving | `reisko-cfr`, `reisko-tree`, `reisko-eval` |
| `reisko-preflop` | Preflop solver with ICM option, library leaves and the multiway estimate | `reisko-cfr`, `reisko-ranges`, `reisko-pushfold`, `reisko-values` |
| `reisko-job` | Description of a library job: situation, betting tree and flops, as stored in the manifest of a pack; the solve of one flop of a job into the blocks of a pack | `reisko-cards`, `reisko-ranges`, `reisko-tree`, `reisko-cfr`, `reisko-postflop`, `reisko-store` |
| `reisko-store` | Storage format: writer, manifest, compression | `reisko-tree`, `reisko-cards` |
| `reisko-reader` | Minimal lookup crate for applications | `reisko-store` format only |
| `reisko-values` | The position-value interface and its estimate implementation. The implementation from a library is in `reisko-study` | `reisko-cards`, `reisko-eval`, `reisko-ranges`, `reisko-pushfold` |
| `reisko-study` | Evaluation of decisions, spot sampler, range views, reports across flops, node locking | `reisko-reader`, `reisko-store`, `reisko-job`, `reisko-values`, `reisko-postflop`, `reisko-cfr`, `reisko-tree`, `reisko-ranges`, `reisko-eval`, `reisko-cards` |
| `reisko-player` | Strategy player, bet-size translation, style profiles, rules for pots without a solution | `reisko-study`, `reisko-preflop`, `reisko-values`, `reisko-ranges`, `reisko-tree`, `reisko-eval`, `reisko-cards` |
| `reisko-cli` | Command-line tools (installs the `reisko` command): solve, generate library, inspect, verify, benchmark | all |

Data flow: generation (`reisko-cli` over `reisko-postflop` and `reisko-preflop`) writes packs through `reisko-store`; applications read them with `reisko-reader`, call `reisko-postflop` for live subgames, `reisko-pushfold` for short stacks, `reisko-study` for drills and study views, and `reisko-player` for training opponents.

Integration model: the project is a Rust library plus command-line tools. Applications use the crates as ordinary dependencies pinned to a release, keep packs in a data folder and run live solves in their own worker process with time and memory limits. There is no network server; one can be added later as a separate crate for applications in other languages.

---

## 21. Build order

1. `reisko-cards`, `reisko-eval`, `reisko-ranges` with exhaustive tests (existing tested code can seed this).
2. `reisko-pushfold` with ICM and its equilibrium checks.
3. `reisko-tree` and `reisko-cfr` with best response, validated on closed-form games.
4. `reisko-postflop` for river, then turn, then flop; benchmarks on ordinary hardware.
5. `reisko-store`, `reisko-reader` and the library tool; generation of one situation end to end with verification.
6. Live subgame solving with budgets and caching.
7. `reisko-values` and `reisko-preflop` with library leaves, ICM and the preflop and postflop iteration.
8. `reisko-study`: spot sampler, range views, reports across flops, node locking.
9. `reisko-player`: strategy player, bet-size translation, style profiles.
10. Documentation, examples, published benchmarks; first public release.

---

## 22. Risks

| Risk | Mitigation |
|---|---|
| Subtle solver errors | Exact exploitability for every result; closed-form and brute-force references; property tests |
| Too slow on ordinary hardware | Few bet sizes by default, vectorized evaluation, isomorphism, published benchmarks before promising coverage |
| Preflop leaves for multiway flops are approximate | Labeled as a model with its measured exploitability; never presented as a full solve |
| Storage grows beyond a few GB | Flop decisions only, quantization with stated error, live turn and river |
| Misuse for real-time assistance | No live-play features; clear documentation (§14) |
| Maintenance load of an open project | A clear contribution policy and scope; non-goals stated up front |
