//! Push/fold games for the Reisko GTO Solver.
//!
//! The crate holds the building blocks of the push/fold solver.
//!
//! - [`icm`] is the Independent Chip Model (ICM). It converts the chip stacks
//!   of two to nine players into shares of the prize pool for any payout
//!   structure.
//! - [`preflop_equity`] is the exact all-in equity of each of the 169 hand
//!   classes against each other before the flop. [`hand_pairs`] is the
//!   number of hand pairs without a shared card behind each value.
//!
//! The ICM is the Malmuth-Harville form. The chance that a player finishes
//! first is the player's share of the chips. The lower places follow by
//! removing the placed player and repeating the rule with the players that
//! are left. See [`icm`] for the details and the handling of empty stacks.
//!
//! The equities are read from a table that is embedded in the crate.
//!
//! This crate is pure: it does no I/O and uses no randomness. Its only global
//! data are constant tables that are filled on first use.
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
mod icm;

pub use equity_table::{hand_pairs, preflop_equity};
pub use icm::{IcmError, MAX_PLAYERS, icm};
