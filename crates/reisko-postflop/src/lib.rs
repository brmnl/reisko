//! Heads-up postflop solver for the Reisko GTO Solver.
//!
//! A [`Subgame`] combines a board, a range for each player and a betting
//! tree from the `reisko-tree` crate. A [`Solver`] computes an equilibrium
//! strategy for it with Discounted CFR and measures how far the strategy is
//! from equilibrium with an exact best response.
//!
//! A subgame starts on the flop, the turn or the river, as its betting tree
//! says. Every later board card is dealt as a chance event.
//! [`Solver::with_threads`] spreads the work below the first dealt card over
//! several threads without changing the result. The threads take the cards
//! from a shared queue.
//!
//! A tree can have rake. The game is then not zero-sum, so the solver
//! reports the value and the best response gain of each player separately.
//! See [`Solver::gains`] and [`Solver::exploitability`].
//!
//! Turn and river cards that differ only by a renaming of suits are solved
//! once when the board and both ranges allow it. See the section on suit
//! isomorphism of [`Subgame`].
//!
//! [`Solver::solve`] runs until a target exploitability or an iteration limit
//! is reached and reports what was reached. [`Solver::simplify`] returns a
//! version of the strategy with one bet size per decision, with pure
//! actions or with both, and states its accuracy loss.
//!
//! [`Solver::strategy_at`] returns the strategy of a decision on any board,
//! and [`Solver::action_values_at`] the value of each action for each hand.
//! [`Solver::hand_values_at`] and [`Solver::best_response_hand_values_at`]
//! return the value of each hand at any node, which a later re-solve of the
//! game below that node starts from.
//!
//! [`Solver::lock`] fixes the strategy of a player at a decision, and a solve
//! then adapts everything else to it.
//!
//! # Re-solving below a node
//!
//! The game below a node of a solved subgame can be solved again on its own,
//! for example with more bet sizes or to a tighter accuracy.
//! [`Solver::reach_at`] gives the ranges at the node and `BetTree::config_at`
//! of the `reisko-tree` crate the tree that starts there.
//! [`Subgame::with_fixed_values`] makes the re-solve safe: the re-solved
//! strategy of a player, played after the stored strategy above the node,
//! cannot be exploited more than the stored solution.
//!
//! A live solve has budgets: an iteration limit in [`SolveOptions`], a
//! limit of the memory of its stored values with
//! [`Solver::with_memory_limit`], and a check that the caller passes to
//! [`Solver::solve_until`] for a time limit or to cancel. A [`LiveKey`]
//! names a live solve, so that results can be cached.
//!
//! [`Subgame::memory_bytes`] reports the memory of the stored values of a
//! solve before it starts, and [`Solver::with_memory_limit`] refuses a
//! subgame whose stored values are above a limit. A solve holds working
//! memory on top, which the limit does not count:
//! [`Subgame::memory_bytes`] says how much.
//! [`Subgame::with_storage`] selects [`Storage::Compact`], which needs a
//! little more than half the memory and more time per iteration.
//!
//! The module [`mod@reference`] defines the reference game that the speed
//! targets of the project refer to.
//!
//! The crate is pure: it does no I/O, uses no randomness and has no global
//! state. The same subgame and settings always give the same result.
//!
//! # Examples
//!
//! ```
//! use reisko_cards::Card;
//! use reisko_cfr::Discount;
//! use reisko_postflop::{Solver, Subgame};
//! use reisko_tree::{BetTree, Street, TreeConfig};
//!
//! let hand = |codes: &str| -> Result<([Card; 2], f64), reisko_cards::ParseCardError> {
//!     let cards = Card::parse_list(codes)?;
//!     Ok(([cards[0], cards[1]], 1.0))
//! };
//! let board = Card::parse_list("Ks 7d 4c 3h 2s")?;
//! let out_of_position = [hand("Kc Kd")?, hand("Ah Qh")?, hand("Qh Jh")?];
//! let in_position = [hand("Ad Kh")?, hand("7h 7c")?, hand("9h 8h")?];
//! // A pot of 100 chips and 200 chips behind, with the default bet sizes.
//! let tree = BetTree::build(&TreeConfig::new(Street::River, 100, 200))?;
//!
//! let subgame = Subgame::new(&board, &out_of_position, &in_position, tree)?;
//! let mut solver = Solver::new(subgame, Discount::dcfr());
//! solver.run(500);
//!
//! // Less than half a percent of the pot.
//! assert!(solver.exploitability_share() < 0.005);
//! // Without rake the two values sum to the starting pot.
//! let values = solver.values();
//! assert!((values[0] + values[1] - 100.0).abs() < 1e-6);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

/// The revision of the results of the solver.
///
/// It is raised by every change that alters what a solve gives for the same
/// subgame and the same settings: a strategy, a value, an exploitability
/// or the iteration at which a solve ends. A change that only makes a solve
/// faster leaves it as it is.
///
/// A program that stores results states this number with them, next to the
/// version of the crate. Stored data of another revision is then never
/// taken for data of this one: it cannot be compared with a new solve, and
/// a job that was started with it cannot be finished. The command-line tool
/// writes it into the version of the solver of a pack and of a work
/// directory, such as `0.1.0+results.1`.
///
/// The tests of `tests/pinned.rs` hold a digest of the results of small
/// solves. A change that renews a digest there, or the iterations of a
/// solve, raises this number.
pub const RESULTS_REVISION: u32 = 3;

mod control;
mod error;
mod hands;
mod live;
mod real;
pub mod reference;
mod simplify;
mod solver;
mod store;
mod subgame;

pub use control::{SolveOptions, SolveReport};
pub use error::PostflopError;
pub use live::LiveKey;
pub use simplify::{Simplification, SimplifiedStrategy};
pub use solver::{NodeStrategy, NodeValues, Solver};
pub use store::Storage;
pub use subgame::Subgame;
