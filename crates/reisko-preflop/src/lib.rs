//! Preflop play for the Reisko GTO Solver.
//!
//! [`PreflopConfig`] describes the table and the raise sizes for 2 to 9
//! players, and [`PreflopTree::build`] expands it into every line of play
//! before the flop.
//!
//! [`solve_heads_up`] solves the tree of two players on the 169 hand
//! classes. Folds and all-ins are settled exactly, and a line that reaches
//! the flop is valued by a source of position values from the
//! `reisko-values` crate. [`evaluate_heads_up`] states what a given
//! strategy on such a tree wins and what a best response gains against it.
//!
//! [`solve_multiway`] solves a tree of up to nine players on a seeded
//! sample of deals and reports what each seat could gain by deviating.
//!
//! Both solvers value the final stacks as chips or, for a tournament, as
//! prize equity under the Independent Chip Model.
//!
//! The crate is pure: it does no I/O and has no global state. Its only
//! randomness is seeded: the sample of deals of [`solve_multiway`], and
//! what a source of position values samples. The same configuration always
//! gives the same tree, and the same tree, source and options the same
//! solution.
//!
//! # Examples
//!
//! ```
//! use reisko_preflop::{PreflopAction, PreflopConfig, PreflopNodeKind, PreflopTree};
//!
//! // Two players with 100 big blinds, blinds of 50 and 100 chips.
//! let config = PreflopConfig::new(2, 10_000, 50, 100)?;
//! let tree = PreflopTree::build(&config)?;
//!
//! // The small blind acts first: fold, raise to 2.5 big blinds or all-in.
//! let PreflopNodeKind::Decision { seat, actions, .. } = tree.nodes()[0].kind() else {
//!     return Err("the root is a decision".into());
//! };
//! assert_eq!(*seat, 0);
//! assert_eq!(
//!     actions,
//!     &[PreflopAction::Fold, PreflopAction::Raise(250), PreflopAction::AllIn(10_000)]
//! );
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod config;
mod heads_up;
mod multiway;
mod pots;
mod prize;
mod tree;

pub use config::{PreflopConfig, PreflopError, RaiseSizes};
pub use heads_up::{
    Decision, HeadsUpSolution, Leaves, SolveOptions, evaluate_heads_up, solve_heads_up,
};
pub use multiway::{MultiwayOptions, MultiwaySolution, solve_multiway};
pub use tree::{PreflopAction, PreflopNode, PreflopNodeKind, PreflopTree, Seat};
