//! Counterfactual regret minimization and best response for the Reisko GTO
//! Solver.
//!
//! This crate solves two-player zero-sum games in extensive form. A game is
//! described through the [`Game`] trait and built into a [`GameTree`]. A
//! [`Solver`] runs Discounted CFR on the tree, and the tree measures how far
//! a strategy is from equilibrium with an exact best response.
//!
//! The crate is pure: it does no I/O, uses no randomness and has no global
//! state. The same game and settings always give the same result.
//!
//! # Examples
//!
//! ```
//! use reisko_cfr::games::KuhnPoker;
//! use reisko_cfr::{Discount, GameTree, Limits, Solver};
//!
//! let tree = GameTree::build(&KuhnPoker, Limits::new())?;
//! let mut solver = Solver::new(tree, Discount::dcfr());
//! let report = solver.run_until(1e-3, 10_000, 100);
//! assert!(report.converged());
//!
//! // With a king, the second player always calls a bet.
//! let strategy = solver.average_strategy();
//! let call = strategy.get("K:b").map(|probabilities| probabilities[1]);
//! assert!(call > Some(0.99));
//! # Ok::<(), reisko_cfr::CfrError>(())
//! ```
//!
//! # Limits
//!
//! [`Limits`] bounds the number of states and the depth of a tree, and with
//! them the memory of a solve. The solver runs for the number of iterations
//! it is given. It does not read the clock: a caller that needs a time limit
//! runs the iterations in batches and checks the time between them.

mod best_response;
mod discount;
mod error;
mod game;
pub mod games;
mod solver;
mod strategy;
mod tree;

pub use discount::{Discount, DiscountFactors};
pub use error::CfrError;
pub use game::{Game, Player, StateKind};
pub use solver::{SolveReport, Solver};
pub use strategy::Strategy;
pub use tree::{GameTree, Limits};
