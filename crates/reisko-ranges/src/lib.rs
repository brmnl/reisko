//! Range notation, weights and hand classes for the Reisko GTO Solver.
//!
//! A [`HandRange`] is a set of two-card hands, each with a weight. It is
//! written in standard range notation such as `TT+, AKs, A5s-A2s, KQo:0.5`.
//! A [`HandClass`] is one of the 169 starting hands of the 13 by 13 matrix,
//! such as `AA`, `AKs` or `AKo`.
//!
//! This crate is pure: it does no I/O and has no global state.
//!
//! # Examples
//!
//! ```
//! use reisko_cards::Card;
//! use reisko_ranges::{HandClass, HandRange};
//!
//! let range: HandRange = "QQ+, AKs, KK:0.5".parse()?;
//! assert_eq!(range.len(), 22);
//! assert_eq!(range.total_weight(), 19.0);
//!
//! // Card removal: an ace on the board blocks combinations with that ace.
//! let board = Card::parse_list("As 7d 2c")?;
//! assert_eq!(range.without(&board).len(), 18);
//!
//! // The canonical notation is compact and parses back to the same range.
//! assert_eq!(range.to_string(), "AA, QQ, AKs, KK:0.5");
//!
//! let class: HandClass = "AKs".parse()?;
//! assert_eq!(class.combos().len(), 4);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod hand_class;
mod range;

pub use hand_class::{HandClass, HandKind, ParseHandClassError};
pub use range::{Combo, HandRange, RangeError};
