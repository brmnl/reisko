//! Betting tree builder for the Reisko GTO Solver.
//!
//! A [`BetTree`] is the tree of betting actions of a heads-up No-Limit
//! Hold'em subgame that starts on the flop, the turn or the river. It is
//! built from a [`TreeConfig`]: the pot, the stacks, the bet and raise sizes,
//! the limits on raising and the rake. The tree knows nothing about cards. A
//! solver combines it with ranges and a board.
//!
//! [`TreeConfig::stats`] reports the size of a tree and an estimate of the
//! memory a solve needs before anything is built. [`BetTree::build`] refuses
//! a tree above the configured limits.
//!
//! This crate is pure: it does no I/O and has no global state. The same
//! configuration always gives the same tree.
//!
//! # Examples
//!
//! ```
//! use reisko_tree::{BetSizes, BetTree, Street, TreeConfig};
//!
//! // A flop subgame: pot 600, 9,700 behind, one bet size and one raise size.
//! let config = TreeConfig::new(Street::Flop, 600, 9_700)
//!     .with_sizes(&BetSizes::new(&[0.5], &[1.0]))
//!     .with_max_raises(1);
//!
//! // Check the size first.
//! let stats = config.stats()?;
//! assert!(stats.nodes() < 5_000);
//!
//! let tree = BetTree::build(&config)?;
//! assert_eq!(tree.len(), stats.nodes());
//! # Ok::<(), reisko_tree::TreeError>(())
//! ```

mod config;
mod error;
mod tree;
mod types;

pub use config::{BetSizes, Rake, TreeConfig};
pub use error::TreeError;
pub use tree::{BetTree, Node, NodeId, NodeKind, TreeStats};
pub use types::{Action, Position, Street};
