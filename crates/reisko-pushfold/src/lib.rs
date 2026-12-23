//! Push/fold games for the Reisko GTO Solver.
//!
//! In a push/fold game every decision is to move all-in or to fold.
//!
//! - [`HeadsUpGame`] is the game of two players: the first player moves
//!   all-in or folds, and the second player calls or folds. Its `solve`
//!   method finds the frequencies of moving all-in and of calling for each of
//!   the 169 hand classes, with the value of the game for each player and
//!   the exploitability. Values are in chips, or in tournament prize equity
//!   through a [`StackValue`].
//! - [`MultiwayGame`] is the game of two to nine players with any stack per
//!   seat: every seat in turn moves all-in, calls an all-in or folds, and
//!   unequal stacks are settled with side pots. Its `solve` method works on a
//!   seeded sample of deals. It reports the value of each seat with its
//!   standard error and the largest gain that each seat could make by
//!   deviating, because such a game can have many equilibria and the solver
//!   is not guaranteed to reach one.
//! - [`icm`] is the Independent Chip Model (ICM). It converts the chip stacks
//!   of two to nine players into shares of the prize pool for any payout
//!   structure.
//! - [`preflop_equity`] is the exact all-in equity of each of the 169 hand
//!   classes against each other before the flop, and [`preflop_tie`] is the
//!   probability of a split pot. [`hand_pairs`] is the number of hand pairs
//!   without a shared card behind each value.
//!
//! The ICM is the Malmuth-Harville form. The chance that a player finishes
//! first is the player's share of the chips. The lower places follow by
//! removing the placed player and repeating the rule with the players that
//! are left. See [`icm`] for the details and the handling of empty stacks.
//!
//! The equities and tie probabilities are read from tables that are embedded
//! in the crate.
//!
//! This crate is pure: it does no I/O. Its only randomness is the seeded
//! sample of deals of [`MultiwayGame`], so the same input always gives the
//! same result. Its only global data are constant tables that are filled on
//! first use.
//!
//! # Examples
//!
//! ```
//! use reisko_pushfold::{HeadsUpGame, SolveOptions, StackValue};
//! use reisko_ranges::HandClass;
//!
//! // Stacks of 8 and 12 big blinds, blinds of 0.5 and 1, no ante.
//! let game = HeadsUpGame::new([8.0, 12.0], 0.5, 1.0, 0.0, StackValue::Chips)?;
//! let solution = game.solve(&SolveOptions::new());
//!
//! // The solution is within a millionth of the blinds of an equilibrium.
//! let evaluation = solution.evaluation();
//! assert!(solution.converged());
//! assert!(evaluation.exploitability() <= 1e-6 * game.pot_value());
//!
//! // With kings the first player moves all-in and the second player calls.
//! let kings: HandClass = "KK".parse()?;
//! assert!(solution.strategy().all_in(kings) > 0.99);
//! assert!(solution.strategy().call(kings) > 0.99);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! ```
//! use reisko_pushfold::icm;
//!
//! // Two players hold 3 and 1 big blinds. First place pays 70, second 30.
//! let equities = icm(&[3.0, 1.0], &[70.0, 30.0])?;
//!
//! // The first player wins three times out of four.
//! assert_eq!(equities, [60.0, 40.0]);
//! # Ok::<(), reisko_pushfold::IcmError>(())
//! ```
//!
//! ```
//! use reisko_pushfold::{hand_pairs, preflop_equity};
//! use reisko_ranges::HandClass;
//!
//! let ace_king: HandClass = "AKs".parse()?;
//! let queens: HandClass = "QQ".parse()?;
//!
//! // The pair is a small favorite. Six pairs meet four suited hands.
//! assert!(preflop_equity(queens, ace_king) > 0.5);
//! assert_eq!(hand_pairs(queens, ace_king), 24);
//! # Ok::<(), reisko_ranges::ParseHandClassError>(())
//! ```

mod equity_table;
mod heads_up;
mod icm;
mod multiway;
mod regrets;
mod value;

pub use equity_table::{hand_pairs, preflop_equity, preflop_tie};
pub use heads_up::{
    HeadsUpError, HeadsUpEvaluation, HeadsUpGame, HeadsUpSolution, HeadsUpStrategy, SolveOptions,
};
pub use icm::{IcmError, MAX_PLAYERS, icm};
pub use multiway::{
    Deals, MultiwayError, MultiwayEvaluation, MultiwayGame, MultiwayOptions, MultiwaySolution,
    MultiwayStrategy,
};
pub use value::StackValue;
