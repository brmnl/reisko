//! Push/fold games for the Reisko GTO Solver.
//!
//! The crate starts with the Independent Chip Model (ICM), which converts the
//! chip stacks of a tournament into shares of the prize pool. [`icm`] takes
//! the stacks of two to nine players and the payouts per place and returns
//! the prize equity of each player.
//!
//! The model is the Malmuth-Harville form of ICM. The chance that a player
//! finishes first is the player's share of the chips. The lower places follow
//! by removing the placed player and repeating the rule with the players that
//! are left. See [`icm`] for the details and the handling of empty stacks.
//!
//! This crate is pure: it does no I/O, uses no randomness and has no global
//! state.
//!
//! # Examples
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

mod icm;

pub use icm::{IcmError, MAX_PLAYERS, icm};
